-- Preserve revisions and committed timestamps from 3701 while allowing placement
-- staging before the reporting owner has bound its Platform identity.
-- Retain the runtime assignment's full generation range even when the locator
-- wire cannot represent the generation and delivery must remain pending.
ALTER TABLE game_recovery_locator_outbox
    DROP CONSTRAINT game_recovery_locator_outbox_scope_ownership_generation_check,
    ALTER COLUMN scope_ownership_generation TYPE NUMERIC(20, 0),
    ALTER COLUMN scope_ownership_generation DROP NOT NULL,
    ALTER COLUMN assignment_epoch DROP NOT NULL,
    ALTER COLUMN source_authority DROP NOT NULL,
    DROP COLUMN conflicted_revision,
    ADD CONSTRAINT game_recovery_locator_outbox_generation_valid
        CHECK (scope_ownership_generation BETWEEN 1 AND 18446744073709551615),
    ADD CONSTRAINT game_recovery_locator_outbox_binding_valid
        CHECK ((assignment_epoch IS NULL) = (source_authority IS NULL));

ALTER TABLE game_recovery_locator_assignments
    DROP CONSTRAINT game_recovery_locator_assignme_scope_ownership_generation_check,
    ALTER COLUMN scope_ownership_generation TYPE NUMERIC(20, 0),
    ADD CONSTRAINT game_recovery_locator_assignment_generation_valid
        CHECK (scope_ownership_generation BETWEEN 1 AND 18446744073709551615);

DROP INDEX game_recovery_locator_outbox_pending;
CREATE INDEX game_recovery_locator_outbox_pending
    ON game_recovery_locator_outbox (world_id, channel_id, character_id)
    WHERE locator_revision > delivered_revision;

-- Placement writers already hold the Character and session fences. A missing
-- reporting binding only defers delivery. Named House and Activity sessions
-- recover through their origin Channel, whose generation is independent.
CREATE OR REPLACE FUNCTION game_stage_recovery_locator(p_session UUID, p_present BOOLEAN)
RETURNS VOID LANGUAGE sql SET search_path = pg_catalog, public, pg_temp AS $$
    INSERT INTO game_recovery_locator_outbox (
        character_id, account_id, world_id, channel_id, present, assignment_epoch,
        scope_ownership_generation, locator_revision, committed_at, source_authority
    )
    SELECT s.character_id, s.account_id, s.runtime_scope_world_id,
           COALESCE(s.runtime_scope_channel_id, s.origin_channel_id),
           p_present, a.assignment_epoch,
           CASE WHEN s.runtime_scope_kind = 1 THEN s.scope_ownership_generation
                ELSE origin.ownership_generation END,
           1, clock_timestamp(), a.source_authority
    FROM game_durability_reconnect_sessions s
    LEFT JOIN game_runtime_scope_assignments origin
      ON s.runtime_scope_kind = 2 AND origin.scope_key =
         '\x01'::bytea || uuid_send(s.runtime_scope_world_id) || uuid_send(s.origin_channel_id)
    LEFT JOIN game_recovery_locator_assignments a
      ON a.world_id = s.runtime_scope_world_id
     AND a.channel_id = COALESCE(s.runtime_scope_channel_id, s.origin_channel_id)
     AND a.scope_ownership_generation = CASE WHEN s.runtime_scope_kind = 1
         THEN s.scope_ownership_generation ELSE origin.ownership_generation END
    WHERE s.game_session_id = p_session
      AND (s.runtime_scope_kind = 1 OR (s.runtime_scope_kind = 2 AND s.origin_channel_id IS NOT NULL))
    ON CONFLICT (character_id) DO UPDATE
        SET account_id = EXCLUDED.account_id, world_id = EXCLUDED.world_id,
            channel_id = EXCLUDED.channel_id, present = EXCLUDED.present,
            assignment_epoch = EXCLUDED.assignment_epoch,
            scope_ownership_generation = EXCLUDED.scope_ownership_generation,
            locator_revision = game_recovery_locator_outbox.locator_revision + 1,
            committed_at = EXCLUDED.committed_at, source_authority = EXCLUDED.source_authority;
$$;

-- Operator down helper. The exclusive lock covers both the check and DROP.
-- Run with the migration owner after stopping locator producers and migrators.
-- Reinstalling after DROP resets revisions. Use the assignment-epoch restore
-- procedure before enabling delivery again.
CREATE OR REPLACE FUNCTION game_drop_recovery_locator_outbox()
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
    DELETE FROM _sqlx_migrations WHERE version IN (3701, 3702);
    DROP FUNCTION game_drop_recovery_locator_outbox();
END;
$$;
