-- World transfers use the same immutable revision chain and receipt as other
-- character services. occurred_at is the durable completion time.
ALTER TABLE game_character_service_changes
    ADD COLUMN from_world_id UUID,
    ADD COLUMN to_world_id UUID,
    DROP CONSTRAINT game_character_service_changes_purpose_check;

-- Find the unnamed lifecycle constraint installed in 2831.
DO $$
DECLARE lifecycle_check NAME;
BEGIN
    SELECT conname INTO STRICT lifecycle_check
    FROM pg_constraint
    WHERE conrelid = 'game_character_service_changes'::regclass AND contype = 'c'
      AND pg_get_constraintdef(oid) LIKE '%old_lifecycle%new_lifecycle%old_name%';
    EXECUTE format('ALTER TABLE game_character_service_changes DROP CONSTRAINT %I', lifecycle_check);
END $$;
ALTER TABLE game_character_service_changes
    ADD CONSTRAINT game_character_service_change_kind CHECK (
        (purpose = 'RENAME' AND old_lifecycle = 1 AND new_lifecycle = 1
            AND game_character_name_key(old_name) <> game_character_name_key(new_name))
        OR (purpose = 'SCHEDULE' AND old_lifecycle = 1 AND new_lifecycle = 3 AND old_name = new_name)
        OR (purpose = 'CANCEL' AND old_lifecycle = 3 AND new_lifecycle = 1 AND old_name = new_name)
        OR (purpose = 'FINALIZE' AND old_lifecycle = 3 AND new_lifecycle = 4 AND old_name = new_name)
        OR (purpose = 'WORLD_TRANSFER' AND old_lifecycle = 1 AND new_lifecycle = 1 AND old_name = new_name)
    ),
    ADD CONSTRAINT game_character_service_change_worlds CHECK (
        CASE WHEN purpose = 'WORLD_TRANSFER' THEN
            from_world_id IS NOT NULL AND to_world_id IS NOT NULL AND from_world_id <> to_world_id
        ELSE from_world_id IS NULL AND to_world_id IS NULL END
    );

CREATE INDEX game_character_service_last_world_transfer
    ON game_character_service_changes(character_id, new_revision DESC)
    WHERE purpose = 'WORLD_TRANSFER';

-- Preserve the composed root guard and admit only the exact World successor
-- proven by this transaction. Other immutable root fields remain protected.
DO $migration$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_character_root_revision_guard()'::regprocedure) INTO STRICT body;
    EXECUTE regexp_replace(body, E'\\mBEGIN\\M', $branch$BEGIN
    IF TG_OP = 'UPDATE'
       AND (to_jsonb(NEW) - ARRAY['world_id','character_revision','name_key'])
           = (to_jsonb(OLD) - ARRAY['world_id','character_revision','name_key'])
       AND EXISTS (
           SELECT 1 FROM game_character_service_changes c
           WHERE c.character_id = OLD.character_id AND c.purpose = 'WORLD_TRANSFER'
             AND c.old_revision = OLD.character_revision AND c.new_revision = NEW.character_revision
             AND c.from_world_id = OLD.world_id AND c.to_world_id = NEW.world_id
             AND c.created_xact_id = pg_current_xact_id()
       )
       AND NOT EXISTS (
           SELECT 1 FROM game_durability_reconnect_sessions s
           WHERE s.character_id = OLD.character_id AND s.session_state IN (1,2)
       )
       AND NOT EXISTS (
           SELECT 1 FROM game_durability_admission_character_guards g
           WHERE g.character_id = OLD.character_id AND g.holder_game_session_id IS NOT NULL
       )
       AND NOT EXISTS (
           SELECT 1 FROM game_durability_admission_account_guards g
           WHERE g.account_id = OLD.account_id AND g.presence_character_id = OLD.character_id
       ) THEN
        RETURN NEW;
    END IF;$branch$);
END
$migration$;

-- A World move and its canonical receipt must describe the same transition.
-- Retain the existing proof for all other purposes.
CREATE OR REPLACE FUNCTION game_character_service_change_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$
BEGIN
    IF NEW.operation_id IS NULL THEN
        IF NOT EXISTS (
            SELECT 1 FROM game_character_service_deletions d
            WHERE d.character_id = NEW.character_id AND d.finalized_at = NEW.occurred_at
              AND d.effective_at <= NEW.occurred_at
        ) THEN
            RAISE EXCEPTION 'service finalization requires its durable deadline';
        END IF;
    ELSIF NOT EXISTS (
        SELECT 1 FROM game_character_service_receipts d
        CROSS JOIN LATERAL (SELECT convert_from(d.intent,'UTF8')::jsonb AS intent,
                                   convert_from(d.receipt,'UTF8')::jsonb AS receipt) wire
        WHERE d.operation_id = NEW.operation_id AND d.result_code = 'CHAR_CMD_OK'
          AND d.created_xact_id = pg_current_xact_id()
          AND (wire.intent->>'character_id')::uuid = NEW.character_id
          AND (wire.intent->>'expected_character_revision')::numeric = NEW.old_revision
          AND d.command = CASE NEW.purpose WHEN 'RENAME' THEN 'RenameCharacter'
                  WHEN 'SCHEDULE' THEN 'ScheduleCharacterDeletion'
                  WHEN 'CANCEL' THEN 'CancelCharacterDeletion'
                  WHEN 'WORLD_TRANSFER' THEN 'TransferCharacterWorld' END
          AND (NEW.purpose <> 'WORLD_TRANSFER' OR (
              d.decided_at = NEW.occurred_at
              AND (wire.intent->>'expected_from_world_id')::uuid = NEW.from_world_id
              AND (wire.intent->>'target_world_id')::uuid = NEW.to_world_id
              AND (wire.receipt->>'from_world_id')::uuid = NEW.from_world_id
              AND (wire.receipt->>'world_id')::uuid = NEW.to_world_id
              AND wire.receipt->>'outcome' = 'COMMITTED'
              AND (wire.receipt->>'character_id')::uuid = NEW.character_id
              AND (wire.receipt->>'character_revision')::numeric = NEW.new_revision
              AND (wire.receipt->>'account_id')::uuid = (wire.intent->>'account_id')::uuid
              AND EXISTS (
                  SELECT 1 FROM game_character_roots r
                  WHERE r.character_id = NEW.character_id
                    AND r.account_id = (wire.intent->>'account_id')::uuid
              )
          ))
    ) THEN
        RAISE EXCEPTION 'service change requires its exact committed receipt';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM game_character_roots r
        WHERE r.character_id = NEW.character_id AND r.character_revision = NEW.new_revision
          AND r.name = NEW.new_name AND r.lifecycle = NEW.new_lifecycle
          AND (NEW.purpose <> 'WORLD_TRANSFER' OR r.world_id = NEW.to_world_id)
    ) THEN
        RAISE EXCEPTION 'service root does not match its revision proof';
    END IF;
    RETURN NULL;
END $$;
