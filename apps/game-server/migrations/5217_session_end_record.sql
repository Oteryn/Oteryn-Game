-- Session-end record (memory design 8.1, part A2). Three additions:
--   * a per-Character external revision, raised in the writer's own transaction by writers of
--     rows that a running session must be told about (not on the Character root, which allows
--     only typed successors, 0009);
--   * the release record an ordinary release, channel switch, activity handoff or house
--     transfer writes in the transaction that ends the session;
--   * a deferred check that RECORDS a session end with no valid reason. It never refuses in
--     this train and never fails the ending transaction.
--
-- Rollback: a forward migration that drops the trigger. The tables are evidence and stay.

CREATE TABLE game_character_external_revisions (
    character_id UUID PRIMARY KEY
        REFERENCES game_character_roots (character_id) ON DELETE CASCADE,
    external_revision BIGINT NOT NULL CHECK (external_revision > 0)
);

CREATE FUNCTION game_raise_character_external_revision(p_character_id UUID) RETURNS BIGINT
LANGUAGE sql AS $$
    INSERT INTO game_character_external_revisions AS r (character_id, external_revision)
    VALUES (p_character_id, 1)
    ON CONFLICT (character_id) DO UPDATE SET external_revision = r.external_revision + 1
    RETURNING r.external_revision
$$;

CREATE TABLE game_session_releases (
    game_session_id UUID NOT NULL
        REFERENCES game_durability_reconnect_sessions (game_session_id) ON DELETE CASCADE,
    character_lease_generation NUMERIC(20, 0) NOT NULL
        CHECK (character_lease_generation BETWEEN 1 AND 18446744073709551615),
    -- 1 ordinary release (logout, loss expiry, staff, bed, arena exit), 2 channel switch,
    -- 3 activity handoff, 4 house entry handoff, 5 house transfer exit.
    released_by SMALLINT NOT NULL CHECK (released_by BETWEEN 1 AND 5),
    database_user TEXT NOT NULL DEFAULT session_user,
    released_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (game_session_id, character_lease_generation)
);

-- No foreign keys: a record is evidence, and writing one must never fail.
CREATE TABLE game_session_end_anomalies (
    anomaly_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    game_session_id UUID NOT NULL,
    character_id UUID NOT NULL,
    character_lease_generation NUMERIC(20, 0) NOT NULL,
    runtime_scope_kind SMALLINT NOT NULL,
    runtime_scope_world_id UUID NOT NULL,
    runtime_scope_channel_id UUID NULL,
    runtime_scope_instance_id UUID NULL,
    runtime_scope_house_key TEXT NULL,
    scope_ownership_generation NUMERIC(20, 0) NOT NULL,
    database_user TEXT NOT NULL DEFAULT session_user,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- SECURITY DEFINER: the roles that end a session get no write on the record, and the check
-- does not depend on their read grants (a missing grant would be swallowed below and lose the
-- record). It reads without row locks, so it adds no lock order to the ending transaction.
-- OLD gives the generations: a predecessor's end raises its scope generation in the same
-- UPDATE (channel session claim), which must not count as a replacement of the scope.
CREATE FUNCTION game_session_end_check() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    BEGIN
        IF EXISTS (
            SELECT 1 FROM game_session_releases r
             WHERE r.game_session_id = OLD.game_session_id
               AND r.character_lease_generation = OLD.character_lease_generation
        ) THEN
            RETURN NULL;
        END IF;
        IF EXISTS (
            SELECT 1 FROM game_runtime_scope_assignments a
             WHERE a.scope_key = CASE
                       WHEN OLD.runtime_scope_kind = 1 THEN
                           '\x01'::BYTEA || uuid_send(OLD.runtime_scope_world_id)
                               || uuid_send(OLD.runtime_scope_channel_id)
                       WHEN OLD.runtime_scope_house_key IS NOT NULL THEN
                           game_house_scope_key(
                               OLD.runtime_scope_world_id, OLD.runtime_scope_house_key)
                       ELSE
                           game_activity_scope_key(
                               OLD.runtime_scope_world_id, OLD.runtime_scope_instance_id)
                   END
               AND (a.ownership_generation > OLD.scope_ownership_generation
                    OR (a.ownership_generation = OLD.scope_ownership_generation
                        AND EXISTS (
                            SELECT 1 FROM game_node_registrations n
                             WHERE n.node_id = a.holder_node_id AND n.state <> 1
                        )))
        ) THEN
            RETURN NULL;
        END IF;
        INSERT INTO game_session_end_anomalies (
            game_session_id, character_id, character_lease_generation,
            runtime_scope_kind, runtime_scope_world_id, runtime_scope_channel_id,
            runtime_scope_instance_id, runtime_scope_house_key, scope_ownership_generation)
        VALUES (
            OLD.game_session_id, OLD.character_id, OLD.character_lease_generation,
            OLD.runtime_scope_kind, OLD.runtime_scope_world_id, OLD.runtime_scope_channel_id,
            OLD.runtime_scope_instance_id, OLD.runtime_scope_house_key,
            OLD.scope_ownership_generation);
    EXCEPTION WHEN OTHERS THEN
        RAISE WARNING 'session end check failed with SQLSTATE %', SQLSTATE;
    END;
    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER game_session_end_recorded
    AFTER UPDATE ON game_durability_reconnect_sessions
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    WHEN (OLD.session_state <> 3 AND NEW.session_state = 3)
    EXECUTE FUNCTION game_session_end_check();

DO $$ BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_raise_character_external_revision(UUID) SET search_path=pg_catalog,%I,pg_temp',
        current_schema());
    EXECUTE format(
        'ALTER FUNCTION game_session_end_check() SET search_path=pg_catalog,%I,pg_temp',
        current_schema());
END $$;

REVOKE ALL ON game_character_external_revisions, game_session_releases,
    game_session_end_anomalies FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_character_external_revisions TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_session_releases TO oteryn_game_runtime;
GRANT SELECT ON game_session_end_anomalies TO oteryn_game_runtime;
GRANT SELECT ON game_character_external_revisions, game_session_releases,
    game_session_end_anomalies TO oteryn_game_control;

REVOKE ALL ON FUNCTION game_raise_character_external_revision(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_raise_character_external_revision(UUID) TO oteryn_game_runtime;
REVOKE ALL ON FUNCTION game_session_end_check() FROM PUBLIC;
