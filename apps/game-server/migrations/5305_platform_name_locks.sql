-- Character name locks decided by Platform (docs/contracts/OTERYN_GAME_NAME_LOCK_STREAM_V1.md).
-- Game reads them as its fourth Platform stream and keeps the latest revision of each. A lock in
-- force is a second source of the answer that refuses a login (error 1128) beside the ADM
-- NAMELOCK decision, and it ends a live session as that decision does.
--
-- Rollback: applied migrations are immutable. A successor turns the stream off; stored locks
-- stay in force until Platform lifts them or the Character is renamed.
ALTER TABLE game_platform_stream_cursors
    DROP CONSTRAINT game_platform_stream_cursors_stream_check,
    ADD CONSTRAINT game_platform_stream_cursors_stream_check CHECK (stream IN (1, 2, 3, 4));
INSERT INTO game_platform_stream_cursors(stream) VALUES (4);

CREATE TABLE game_platform_name_locks (
    sanction_stream_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(sanction_stream_id)),
    -- No foreign key: after a restore of Game a lock can name a Character that is not back yet.
    character_id UUID NOT NULL,
    decision_revision BIGINT NOT NULL CHECK (decision_revision > 0),
    active BOOLEAN NOT NULL,
    reason_code INTEGER NOT NULL CHECK (reason_code BETWEEN 0 AND 65535),
    -- NULL: permanent.
    expires_at_ms BIGINT CHECK (expires_at_ms > 0),
    -- The rename that ended this revision in Game, before Platform lifted it.
    rename_operation_id UUID REFERENCES game_character_service_receipts
        DEFERRABLE INITIALLY DEFERRED,
    store_operation_id UUID REFERENCES store_delivery_receipts(operation_id)
        DEFERRABLE INITIALLY DEFERRED,
    accepted_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CONSTRAINT game_platform_name_lock_rename CHECK (
        num_nonnulls(rename_operation_id, store_operation_id) <= 1
        AND (active OR num_nonnulls(rename_operation_id, store_operation_id) = 0))
);
CREATE INDEX game_platform_name_locks_character
    ON game_platform_name_locks(character_id) WHERE active;
CREATE INDEX game_platform_name_locks_rename
    ON game_platform_name_locks(rename_operation_id) WHERE rename_operation_id IS NOT NULL;
CREATE INDEX game_platform_name_locks_store
    ON game_platform_name_locks(store_operation_id) WHERE store_operation_id IS NOT NULL;

-- An event that contradicts the stored lock changes nothing and is kept once for a person.
CREATE TABLE game_platform_name_lock_conflicts (
    sanction_stream_id UUID NOT NULL REFERENCES game_platform_name_locks,
    character_id UUID NOT NULL,
    decision_revision BIGINT NOT NULL,
    active BOOLEAN NOT NULL,
    reason_code INTEGER NOT NULL,
    expires_at_ms BIGINT,
    received_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE NULLS NOT DISTINCT (sanction_stream_id, character_id, decision_revision, active,
        reason_code, expires_at_ms)
);

-- 1 applied, 2 the stored event again, 3 older than the stored one, 4 conflict. The caller holds
-- the admission relation locks, so no session of the Character starts beside a new lock.
CREATE FUNCTION game_platform_name_lock_accept(
    p_stream UUID, p_character UUID, p_revision BIGINT, p_active BOOLEAN, p_reason INTEGER,
    p_expires BIGINT
) RETURNS SMALLINT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    stored game_platform_name_locks%ROWTYPE;
BEGIN
    INSERT INTO game_platform_name_locks(sanction_stream_id, character_id, decision_revision,
        active, reason_code, expires_at_ms)
    VALUES (p_stream, p_character, p_revision, p_active, p_reason, p_expires)
    ON CONFLICT (sanction_stream_id) DO NOTHING;
    IF NOT FOUND THEN
        SELECT * INTO STRICT stored FROM game_platform_name_locks
            WHERE sanction_stream_id = p_stream FOR UPDATE;
        IF stored.character_id <> p_character OR (stored.decision_revision = p_revision
            AND (stored.active, stored.reason_code, stored.expires_at_ms)
                IS DISTINCT FROM (p_active, p_reason, p_expires)) THEN
            INSERT INTO game_platform_name_lock_conflicts(sanction_stream_id, character_id,
                decision_revision, active, reason_code, expires_at_ms)
            VALUES (p_stream, p_character, p_revision, p_active, p_reason, p_expires)
            ON CONFLICT DO NOTHING;
            RETURN 4;
        END IF;
        IF stored.decision_revision = p_revision THEN RETURN 2; END IF;
        IF stored.decision_revision > p_revision THEN RETURN 3; END IF;
        -- A higher revision is a new decision: it also counts after a rename.
        UPDATE game_platform_name_locks
            SET decision_revision = p_revision, active = p_active, reason_code = p_reason,
                expires_at_ms = p_expires, rename_operation_id = NULL, store_operation_id = NULL,
                accepted_at = clock_timestamp()
            WHERE sanction_stream_id = p_stream;
    END IF;
    IF p_active AND (p_expires IS NULL OR p_expires > game_platform_enforcement_now_ms()) THEN
        UPDATE game_durability_reconnect_sessions SET security_revoked = true
            WHERE character_id = p_character AND session_state IN (1, 2) AND NOT security_revoked;
    END IF;
    RETURN 1;
END
$$;

-- The one answer to "is this Character name locked": the ADM decision or Platform's lock.
CREATE OR REPLACE FUNCTION game_enforcement_namelocked(p_character uuid)
RETURNS boolean LANGUAGE sql VOLATILE SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT FROM public.game_platform_enforcement_streams
        WHERE character_id = p_character AND profile = 'NAMELOCK' AND state = 'ACTIVE'
    ) OR EXISTS (
        SELECT FROM public.game_platform_name_locks
        WHERE character_id = p_character AND active
          AND rename_operation_id IS NULL AND store_operation_id IS NULL
          AND (expires_at_ms IS NULL OR expires_at_ms > public.game_platform_enforcement_now_ms())
    )
$$;

ALTER FUNCTION game_platform_name_lock_accept(UUID, UUID, BIGINT, BOOLEAN, INTEGER, BIGINT)
    SET search_path = pg_catalog, public, pg_temp;
REVOKE ALL ON FUNCTION game_platform_name_lock_accept(UUID, UUID, BIGINT, BOOLEAN, INTEGER, BIGINT)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_platform_name_lock_accept(UUID, UUID, BIGINT, BOOLEAN, INTEGER, BIGINT)
    TO oteryn_game_runtime;
REVOKE ALL ON game_platform_name_locks, game_platform_name_lock_conflicts FROM PUBLIC;
GRANT SELECT, UPDATE (rename_operation_id, store_operation_id)
    ON game_platform_name_locks TO oteryn_game_runtime;
GRANT SELECT ON game_platform_name_locks, game_platform_name_lock_conflicts TO oteryn_game_control;
