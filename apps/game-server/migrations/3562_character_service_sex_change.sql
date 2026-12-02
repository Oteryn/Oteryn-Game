ALTER TABLE game_character_service_changes
    ADD COLUMN old_sex SMALLINT,
    ADD COLUMN new_sex SMALLINT,
    DROP CONSTRAINT game_character_service_changes_purpose_check;

-- 2831 left the original transition-shape constraint unnamed.
DO $$
DECLARE shape NAME;
BEGIN
    SELECT conname INTO STRICT shape FROM pg_constraint
    WHERE conrelid='game_character_service_changes'::regclass AND contype='c'
      AND pg_get_constraintdef(oid) LIKE '%RENAME%old_lifecycle%';
    EXECUTE format('ALTER TABLE game_character_service_changes DROP CONSTRAINT %I', shape);
END $$;

ALTER TABLE game_character_service_changes
    ADD CONSTRAINT game_character_service_changes_shape CHECK (
        (purpose='SEX_CHANGE' AND old_lifecycle=1 AND new_lifecycle=1 AND old_name=new_name
         AND old_sex IS NOT NULL AND new_sex IS NOT NULL
         AND old_sex IN (1,2) AND new_sex IN (1,2) AND old_sex<>new_sex)
        OR (old_sex IS NULL AND new_sex IS NULL AND (
            (purpose='RENAME' AND old_lifecycle=1 AND new_lifecycle=1 AND game_character_name_key(old_name)<>game_character_name_key(new_name))
            OR (purpose='SCHEDULE' AND old_lifecycle=1 AND new_lifecycle=3 AND old_name=new_name)
            OR (purpose='CANCEL' AND old_lifecycle=3 AND new_lifecycle=1 AND old_name=new_name)
            OR (purpose='FINALIZE' AND old_lifecycle=3 AND new_lifecycle=4 AND old_name=new_name)
        ))
    );

-- Keep every existing root guard and handle sex changes before any of its other paths.
DO $$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_character_root_revision_guard()'::regprocedure) INTO STRICT body;
    body := replace(body, E'BEGIN\n', $guard$BEGIN
    IF TG_OP='UPDATE' AND NEW.sex IS DISTINCT FROM OLD.sex THEN
        IF (to_jsonb(NEW)-ARRAY['sex','name_key','character_revision'])=(to_jsonb(OLD)-ARRAY['sex','name_key','character_revision'])
           AND EXISTS (
            SELECT 1 FROM game_character_service_changes t
            WHERE t.character_id=OLD.character_id AND t.purpose='SEX_CHANGE'
              AND t.old_revision=OLD.character_revision AND t.new_revision=NEW.character_revision
              AND t.old_sex=OLD.sex AND t.new_sex=NEW.sex
              AND t.created_xact_id=pg_current_xact_id()
           ) THEN RETURN NEW; END IF;
        RAISE EXCEPTION 'Character sex change requires its exact service transition' USING ERRCODE='23514';
    END IF;
$guard$);
    EXECUTE body;
END $$;

DROP TRIGGER game_character_sex_immutable ON game_character_roots;
GRANT UPDATE(sex) ON game_character_roots TO oteryn_game_runtime;

CREATE OR REPLACE FUNCTION game_character_service_change_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$
BEGIN
    IF NEW.operation_id IS NULL THEN
        IF NOT EXISTS (
            SELECT 1 FROM game_character_service_deletions d
            WHERE d.character_id=NEW.character_id AND d.finalized_at=NEW.occurred_at AND d.effective_at<=NEW.occurred_at
        ) THEN RAISE EXCEPTION 'service finalization requires its durable deadline'; END IF;
    ELSIF NOT EXISTS (
        SELECT 1 FROM game_character_service_receipts d
        CROSS JOIN LATERAL (SELECT convert_from(d.intent,'UTF8')::jsonb AS facts) i
        WHERE d.operation_id=NEW.operation_id AND d.result_code='CHAR_CMD_OK'
          AND d.created_xact_id=pg_current_xact_id()
          AND (i.facts->>'character_id')::uuid=NEW.character_id
          AND (i.facts->>'expected_character_revision')::numeric=NEW.old_revision
          AND d.command=CASE NEW.purpose
              WHEN 'RENAME' THEN 'RenameCharacter'
              WHEN 'SCHEDULE' THEN 'ScheduleCharacterDeletion'
              WHEN 'CANCEL' THEN 'CancelCharacterDeletion'
              WHEN 'SEX_CHANGE' THEN 'ChangeCharacterSex'
          END
          AND (NEW.purpose<>'SEX_CHANGE' OR (i.facts->>'requested_sex')::smallint=NEW.new_sex)
    ) THEN RAISE EXCEPTION 'service change requires its exact committed receipt'; END IF;
    IF NOT EXISTS (
        SELECT 1 FROM game_character_roots r
        WHERE r.character_id=NEW.character_id AND r.character_revision=NEW.new_revision
          AND r.name=NEW.new_name AND r.lifecycle=NEW.new_lifecycle
          AND (NEW.purpose<>'SEX_CHANGE' OR r.sex=NEW.new_sex)
    ) THEN RAISE EXCEPTION 'service root does not match its revision proof'; END IF;
    RETURN NULL;
END $$;
