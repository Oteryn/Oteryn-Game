-- Session-end record (memory design 8.1, part A2). Three additions:
--   * a per-Character external revision, raised in the writer's own transaction by writers of
--     rows that a running session must be told about (not on the Character root, which allows
--     only typed successors, 0009);
--   * the release record an ordinary release, channel switch, activity handoff or house
--     transfer writes in the transaction that ends the session;
--   * a deferred check that RECORDS a session end with no valid reason.
-- Neither the record nor the check refuses anything in this train: an error in one of them
-- becomes a warning, so a login, reconnect, channel switch or logout works as before.
-- Growth is bounded: one release row and one revision row per Character, and the newest
-- 10,000 anomalies.
--
-- Rollback: a forward migration that drops the trigger. The tables are evidence and stay.

-- No foreign keys on the three tables: a Character root is never deleted, and a key check would
-- lock the root behind a session row that its other writers take after it.
CREATE TABLE game_character_external_revisions (
    character_id UUID PRIMARY KEY,
    external_revision BIGINT NOT NULL CHECK (external_revision > 0)
);

-- An error here refuses the calling write on purpose: a raise that is lost would leave a running
-- session with stale rows.
CREATE FUNCTION game_raise_character_external_revision(p_character_id UUID) RETURNS BIGINT
LANGUAGE sql AS $$
    INSERT INTO game_character_external_revisions AS r (character_id, external_revision)
    VALUES (p_character_id, 1)
    ON CONFLICT (character_id) DO UPDATE SET external_revision = r.external_revision + 1
    RETURNING r.external_revision
$$;

-- The last release of each Character. A Character has one session at a time, so the row of an
-- earlier session is no longer read once a later one ends.
CREATE TABLE game_session_releases (
    character_id UUID PRIMARY KEY,
    game_session_id UUID NOT NULL,
    character_lease_generation NUMERIC(20, 0) NOT NULL
        CHECK (character_lease_generation BETWEEN 1 AND 18446744073709551615),
    -- 1 ordinary release (logout, loss expiry, staff, bed, arena exit), 2 channel switch,
    -- 3 activity handoff, 4 house entry handoff, 5 house transfer exit.
    released_by SMALLINT NOT NULL CHECK (released_by BETWEEN 1 AND 5),
    database_user TEXT NOT NULL DEFAULT session_user,
    released_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- Called by the transaction that ends the session. It does not filter on the session state: bed
-- sleep has already made the row terminal in SQL when the ordinary release gets here.
-- SECURITY INVOKER and executable by every role: whichever role ends a session reaches the block
-- below, so a missing table grant is a warning too. The function gives no role a right it lacks.
-- A canceled statement or its timeout is swallowed on purpose: the session must still end, and
-- the check then records the missing release.
CREATE FUNCTION game_record_session_release(p_game_session_id UUID, p_released_by SMALLINT)
RETURNS VOID LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO game_session_releases AS r (
        character_id, game_session_id, character_lease_generation, released_by)
    SELECT s.character_id, s.game_session_id, s.character_lease_generation, p_released_by
      FROM game_durability_reconnect_sessions s
     WHERE s.game_session_id = p_game_session_id
    ON CONFLICT (character_id) DO UPDATE
        SET game_session_id = EXCLUDED.game_session_id,
            character_lease_generation = EXCLUDED.character_lease_generation,
            released_by = EXCLUDED.released_by,
            database_user = EXCLUDED.database_user,
            released_at = EXCLUDED.released_at
        WHERE (r.game_session_id, r.character_lease_generation)
            IS DISTINCT FROM (EXCLUDED.game_session_id, EXCLUDED.character_lease_generation);
EXCEPTION WHEN query_canceled OR OTHERS THEN
    RAISE WARNING 'session release record failed with SQLSTATE %', SQLSTATE;
END;
$$;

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
DECLARE
    v_anomaly BIGINT;
BEGIN
    BEGIN
        IF EXISTS (
            SELECT 1 FROM game_session_releases r
             WHERE r.character_id = OLD.character_id
               AND r.game_session_id = OLD.game_session_id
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
        -- A house eviction ends the sessions inside the house in SQL (4332), in the transaction
        -- that writes its disposition.
        IF OLD.runtime_scope_house_key IS NOT NULL AND EXISTS (
            SELECT 1 FROM game_house_dispositions d
             WHERE d.world_id = OLD.runtime_scope_world_id
               AND d.house_key = OLD.runtime_scope_house_key
               AND d.cause = 'EVICTION' AND d.state <> 4 AND d.released_at IS NULL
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
            OLD.scope_ownership_generation)
        RETURNING anomaly_id INTO v_anomaly;
        DELETE FROM game_session_end_anomalies
         WHERE anomaly_id IN (
            SELECT a.anomaly_id FROM game_session_end_anomalies a
             WHERE a.anomaly_id <= v_anomaly - 10000
             ORDER BY a.anomaly_id LIMIT 100
               FOR UPDATE SKIP LOCKED);
    EXCEPTION WHEN query_canceled OR OTHERS THEN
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
        'ALTER FUNCTION game_record_session_release(UUID, SMALLINT) SET search_path=pg_catalog,%I,pg_temp',
        current_schema());
    EXECUTE format(
        'ALTER FUNCTION game_session_end_check() SET search_path=pg_catalog,%I,pg_temp',
        current_schema());
END $$;

REVOKE ALL ON game_character_external_revisions, game_session_releases,
    game_session_end_anomalies FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_character_external_revisions TO oteryn_game_runtime;
GRANT SELECT, INSERT, UPDATE ON game_session_releases TO oteryn_game_runtime;
GRANT SELECT ON game_session_end_anomalies TO oteryn_game_runtime;
GRANT SELECT ON game_character_external_revisions, game_session_releases,
    game_session_end_anomalies TO oteryn_game_control;

REVOKE ALL ON FUNCTION game_raise_character_external_revision(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_raise_character_external_revision(UUID) TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_record_session_release(UUID, SMALLINT) TO PUBLIC;
REVOKE ALL ON FUNCTION game_session_end_check() FROM PUBLIC;
