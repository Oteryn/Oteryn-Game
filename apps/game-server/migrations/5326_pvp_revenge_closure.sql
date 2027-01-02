-- Only the fenced death transaction of the original killer can close an open mark.
DO $patch$
DECLARE
    body TEXT := pg_get_functiondef('game_character_pvp_receipt_guard()'::regprocedure);
    anchor CONSTANT TEXT := $old$            RAISE EXCEPTION 'a revenge mark is closed by the avenging death transaction (PVP-DEATH-1)'$old$;
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) <> length(anchor) THEN
        RAISE EXCEPTION 'expected one revenge-mark guard anchor';
    END IF;
    EXECUTE replace(body, anchor, $new$            IF OLD.avenged_at IS NULL AND OLD.expires_at > statement_timestamp()
               AND NEW.avenged_at IS NOT NULL
               AND (to_jsonb(NEW) - 'avenged_at') = (to_jsonb(OLD) - 'avenged_at')
               AND EXISTS (
                   SELECT 1 FROM game_character_death_receipts d
                   JOIN game_character_pvp_ledger l
                     ON l.victim_character_id = d.character_id
                    AND l.contributor_character_id = OLD.victim_character_id
                    AND l.last_at >= statement_timestamp() - interval '5 minutes'
                   WHERE d.character_id = OLD.killer_character_id
                     AND d.created_xact_id = pg_current_xact_id()
               )
               AND OLD.death_occurrence_id = (
                   SELECT mark.death_occurrence_id FROM game_character_revenge_marks mark
                   WHERE mark.victim_character_id = OLD.victim_character_id
                     AND mark.killer_character_id = OLD.killer_character_id
                     AND mark.avenged_at IS NULL AND mark.expires_at > statement_timestamp()
                   ORDER BY mark.created_at, mark.death_occurrence_id LIMIT 1
               ) THEN
                NEW.avenged_at := statement_timestamp();
                RETURN NEW;
            END IF;
            RAISE EXCEPTION 'a revenge mark is closed by the avenging death transaction (PVP-DEATH-1)'$new$);
END;
$patch$;
GRANT UPDATE (avenged_at) ON game_character_revenge_marks TO oteryn_game_runtime;
