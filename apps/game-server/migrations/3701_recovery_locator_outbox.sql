-- Retain the configured Platform epoch and readiness authority for each
-- committing Channel owner, including releases by the offline executor.
CREATE TABLE game_recovery_locator_assignments (
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    scope_ownership_generation BIGINT NOT NULL CHECK (scope_ownership_generation BETWEEN 1 AND 9007199254740991),
    assignment_epoch BIGINT NOT NULL CHECK (assignment_epoch BETWEEN 1 AND 9007199254740991),
    source_authority TEXT NOT NULL,
    PRIMARY KEY (world_id, channel_id, scope_ownership_generation)
);
REVOKE ALL ON game_recovery_locator_assignments FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_recovery_locator_assignments TO oteryn_game_runtime;

CREATE TABLE game_recovery_locator_outbox (
    character_id UUID PRIMARY KEY,
    account_id UUID NOT NULL,
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    present BOOLEAN NOT NULL,
    assignment_epoch BIGINT NOT NULL CHECK (assignment_epoch BETWEEN 1 AND 9007199254740991),
    scope_ownership_generation BIGINT NOT NULL CHECK (scope_ownership_generation BETWEEN 1 AND 9007199254740991),
    locator_revision BIGINT NOT NULL CHECK (locator_revision BETWEEN 1 AND 9007199254740991),
    committed_at TIMESTAMPTZ NOT NULL,
    delivered_revision BIGINT NOT NULL DEFAULT 0 CHECK (delivered_revision BETWEEN 0 AND locator_revision),
    conflicted_revision BIGINT NOT NULL DEFAULT 0 CHECK (conflicted_revision BETWEEN 0 AND locator_revision),
    source_authority TEXT NOT NULL
);
CREATE INDEX game_recovery_locator_outbox_pending
    ON game_recovery_locator_outbox (world_id, channel_id, scope_ownership_generation, assignment_epoch, character_id)
    WHERE locator_revision > delivered_revision;
REVOKE ALL ON game_recovery_locator_outbox FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_recovery_locator_outbox TO oteryn_game_runtime;
GRANT SELECT ON game_recovery_locator_outbox TO oteryn_game_control;

-- Call only after the owning placement writer has fenced and staged the
-- session change. Historical setups without a declared epoch and Instance
-- sessions have no Channel locator to report.
CREATE FUNCTION game_stage_recovery_locator(p_session UUID, p_present BOOLEAN)
RETURNS VOID LANGUAGE sql SET search_path = pg_catalog, public, pg_temp AS $$
    INSERT INTO game_recovery_locator_outbox (
        character_id, account_id, world_id, channel_id, present, assignment_epoch,
        scope_ownership_generation, locator_revision, committed_at, source_authority
    )
    SELECT s.character_id, s.account_id, a.world_id, a.channel_id, p_present, a.assignment_epoch,
           a.scope_ownership_generation, 1, clock_timestamp(), a.source_authority
    FROM game_durability_reconnect_sessions s
    JOIN game_recovery_locator_assignments a
      ON a.world_id = s.runtime_scope_world_id AND a.channel_id = s.runtime_scope_channel_id
     AND a.scope_ownership_generation = CASE
         WHEN s.scope_ownership_generation BETWEEN 1 AND 9007199254740991
         THEN s.scope_ownership_generation::bigint END
    WHERE s.game_session_id = p_session AND s.runtime_scope_kind = 1
    FOR SHARE OF a
    ON CONFLICT (character_id) DO UPDATE
        SET account_id = EXCLUDED.account_id, world_id = EXCLUDED.world_id,
            channel_id = EXCLUDED.channel_id, present = EXCLUDED.present,
            assignment_epoch = EXCLUDED.assignment_epoch,
            scope_ownership_generation = EXCLUDED.scope_ownership_generation,
            locator_revision = game_recovery_locator_outbox.locator_revision + 1,
            committed_at = EXCLUDED.committed_at, source_authority = EXCLUDED.source_authority;
$$;
REVOKE ALL ON FUNCTION game_stage_recovery_locator(UUID, BOOLEAN) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_stage_recovery_locator(UUID, BOOLEAN) TO oteryn_game_runtime;

-- Keep the executor's existing allowlisted entry point. Its role gets no
-- outbox privileges and can produce an ABSENT locator only through the
-- existing signed-request and terminal fences.
ALTER FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT)
    RENAME TO game_admin_offline_terminal_before_locator;
REVOKE ALL ON FUNCTION game_admin_offline_terminal_before_locator(BYTEA, BIGINT, TEXT)
    FROM oteryn_game_offline_executor;
CREATE FUNCTION game_admin_offline_terminal(p_request BYTEA, p_decided BIGINT, p_lifecycle TEXT)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    PERFORM game_admin_offline_terminal_before_locator(p_request, p_decided, p_lifecycle);
    PERFORM game_stage_recovery_locator(
        (game_admin_offline_logout_request(p_request)->'action'->'request'->>'session')::UUID, false);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT)
    TO oteryn_game_offline_executor;

-- Operator down helper. The exclusive lock covers both the check and DROP.
-- Run with the migration owner after stopping locator producers and migrators.
-- Reinstalling after DROP resets revisions. Use the assignment-epoch restore
-- procedure before enabling delivery again.
CREATE FUNCTION game_drop_recovery_locator_outbox()
RETURNS VOID LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    LOCK TABLE game_recovery_locator_outbox IN ACCESS EXCLUSIVE MODE;
    IF EXISTS (SELECT 1 FROM game_recovery_locator_outbox WHERE locator_revision > delivered_revision) THEN
        RAISE EXCEPTION 'recovery locator outbox has undelivered rows' USING ERRCODE = '55000';
    END IF;
    DROP FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT);
    ALTER FUNCTION game_admin_offline_terminal_before_locator(BYTEA, BIGINT, TEXT)
        RENAME TO game_admin_offline_terminal;
    GRANT EXECUTE ON FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT)
        TO oteryn_game_offline_executor;
    DROP FUNCTION game_stage_recovery_locator(UUID, BOOLEAN);
    DROP TABLE game_recovery_locator_outbox, game_recovery_locator_assignments;
    DELETE FROM _sqlx_migrations WHERE version = 3701;
    DROP FUNCTION game_drop_recovery_locator_outbox();
END;
$$;
REVOKE ALL ON FUNCTION game_drop_recovery_locator_outbox() FROM PUBLIC;
