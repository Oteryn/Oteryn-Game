-- Preserve revisions and committed timestamps from 3701 while allowing placement
-- staging before the reporting owner has bound its Platform identity.
-- Retain the runtime assignment's full generation range even when the locator
-- wire cannot represent the generation and delivery must remain pending.
-- Both 3611 rent tick exits create an EVICTION before terminalizing that
-- House's sessions. Stage only those transitions, since explicit logout and
-- transfers already publish their own terminal or destination placement.
CREATE OR REPLACE FUNCTION game_stage_evicted_house_locator()
RETURNS TRIGGER LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM game_house_dispositions
        WHERE world_id = NEW.world_id AND house_key = NEW.runtime_scope_house_key
          AND state = 1 AND cause = 'EVICTION' AND written_xact_id = pg_current_xact_id()
    ) THEN
        PERFORM game_stage_recovery_locator(NEW.game_session_id, false);
    END IF;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_stage_evicted_house_locator() FROM PUBLIC;
CREATE OR REPLACE TRIGGER game_stage_evicted_house_locator
    AFTER UPDATE OF session_state ON game_durability_reconnect_sessions
    FOR EACH ROW WHEN (NEW.runtime_scope_house_key IS NOT NULL AND OLD.session_state IN (1, 2)
                       AND NEW.session_state = 3)
    EXECUTE FUNCTION game_stage_evicted_house_locator();

-- Widen the generation domain and relax the binding columns in place. Keep
-- the 3701 index and conflict marker for nodes still polling during deploy.
DO $expand$
BEGIN
    IF EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conrelid = 'game_recovery_locator_outbox'::regclass
          AND conname = 'game_recovery_locator_outbox_scope_ownership_generation_check'
    ) THEN
        ALTER TABLE game_recovery_locator_outbox
            DROP CONSTRAINT IF EXISTS game_recovery_locator_outbox_scope_ownership_generation_check,
            ALTER COLUMN scope_ownership_generation TYPE NUMERIC(20, 0),
            ALTER COLUMN scope_ownership_generation DROP NOT NULL,
            ALTER COLUMN assignment_epoch DROP NOT NULL,
            ALTER COLUMN source_authority DROP NOT NULL,
            ADD CONSTRAINT game_recovery_locator_outbox_generation_valid
                CHECK (scope_ownership_generation BETWEEN 1 AND 18446744073709551615),
            ADD CONSTRAINT game_recovery_locator_outbox_binding_valid
                CHECK ((assignment_epoch IS NULL) = (source_authority IS NULL));

        ALTER TABLE game_recovery_locator_assignments
            DROP CONSTRAINT IF EXISTS game_recovery_locator_assignme_scope_ownership_generation_check,
            ALTER COLUMN scope_ownership_generation TYPE NUMERIC(20, 0),
            ADD CONSTRAINT game_recovery_locator_assignment_generation_valid
                CHECK (scope_ownership_generation BETWEEN 1 AND 18446744073709551615);
    END IF;
END;
$expand$;

CREATE INDEX IF NOT EXISTS game_recovery_locator_outbox_channel_pending
    ON game_recovery_locator_outbox (world_id, channel_id, character_id)
    WHERE locator_revision > delivered_revision;

-- Both placement and reporter rebinding publish content through this writer.
-- A revision identifies one immutable payload, including the sender binding.
CREATE OR REPLACE FUNCTION game_write_recovery_locator(
    p_character UUID, p_account UUID, p_world UUID, p_channel UUID, p_present BOOLEAN,
    p_epoch BIGINT, p_generation NUMERIC, p_source TEXT, p_committed TIMESTAMPTZ
)
RETURNS BIGINT LANGUAGE sql SET search_path = pg_catalog, public, pg_temp AS $$
    INSERT INTO game_recovery_locator_outbox (
        character_id, account_id, world_id, channel_id, present, assignment_epoch,
        scope_ownership_generation, locator_revision, committed_at, source_authority
    )
    VALUES (p_character, p_account, p_world, p_channel, p_present, p_epoch,
            p_generation, 1, p_committed, p_source)
    ON CONFLICT (character_id) DO UPDATE
        SET account_id = EXCLUDED.account_id, world_id = EXCLUDED.world_id,
            channel_id = EXCLUDED.channel_id, present = EXCLUDED.present,
            assignment_epoch = EXCLUDED.assignment_epoch,
            scope_ownership_generation = EXCLUDED.scope_ownership_generation,
            locator_revision = game_recovery_locator_outbox.locator_revision + 1,
            committed_at = EXCLUDED.committed_at, source_authority = EXCLUDED.source_authority
    RETURNING locator_revision;
$$;
REVOKE ALL ON FUNCTION game_write_recovery_locator(UUID, UUID, UUID, UUID, BOOLEAN, BIGINT, NUMERIC, TEXT, TIMESTAMPTZ) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_write_recovery_locator(UUID, UUID, UUID, UUID, BOOLEAN, BIGINT, NUMERIC, TEXT, TIMESTAMPTZ)
    TO oteryn_game_runtime;

-- Placement writers already hold the Character and session fences. A missing
-- reporting binding only defers delivery. Named House and Activity sessions
-- recover through their origin Channel, whose generation is independent.
CREATE OR REPLACE FUNCTION game_stage_recovery_locator(p_session UUID, p_present BOOLEAN)
RETURNS VOID LANGUAGE sql SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT game_write_recovery_locator(
        s.character_id, s.account_id, s.runtime_scope_world_id,
        COALESCE(s.runtime_scope_channel_id, s.origin_channel_id),
        p_present, a.assignment_epoch,
        CASE WHEN s.runtime_scope_kind = 1 THEN s.scope_ownership_generation
             ELSE origin.ownership_generation END,
        a.source_authority, clock_timestamp()
    )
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
      AND (s.runtime_scope_kind = 1 OR (s.runtime_scope_kind = 2 AND s.origin_channel_id IS NOT NULL));
$$;

-- Operator down helper. The exclusive lock covers both the check and DROP.
-- Run with the migration owner after stopping locator producers and migrators.
-- Reinstalling after DROP resets revisions. Use the assignment-epoch restore
-- procedure before enabling delivery again.
CREATE OR REPLACE FUNCTION game_drop_recovery_locator_outbox()
RETURNS VOID LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    LOCK TABLE game_durability_reconnect_sessions, game_recovery_locator_outbox
        IN ACCESS EXCLUSIVE MODE;
    IF EXISTS (SELECT 1 FROM game_recovery_locator_outbox WHERE locator_revision > delivered_revision) THEN
        RAISE EXCEPTION 'recovery locator outbox has undelivered rows' USING ERRCODE = '55000';
    END IF;
    DROP FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT);
    ALTER FUNCTION game_admin_offline_terminal_before_locator(BYTEA, BIGINT, TEXT)
        RENAME TO game_admin_offline_terminal;
    GRANT EXECUTE ON FUNCTION game_admin_offline_terminal(BYTEA, BIGINT, TEXT)
        TO oteryn_game_offline_executor;
    DROP TRIGGER game_stage_evicted_house_locator ON game_durability_reconnect_sessions;
    DROP FUNCTION game_stage_evicted_house_locator();
    DROP FUNCTION game_stage_recovery_locator(UUID, BOOLEAN);
    DROP FUNCTION game_write_recovery_locator(UUID, UUID, UUID, UUID, BOOLEAN, BIGINT, NUMERIC, TEXT, TIMESTAMPTZ);
    DROP TABLE game_recovery_locator_outbox, game_recovery_locator_assignments;
    DELETE FROM _sqlx_migrations WHERE version IN (3701, 3702);
    DROP FUNCTION game_drop_recovery_locator_outbox();
END;
$$;
