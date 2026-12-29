-- Julius can replace a missing map without progressing the mission.
DO $migration$
DECLARE body text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT body FROM pg_constraint
    WHERE conrelid = 'game_character_quest_receipts'::regclass
      AND conname = 'game_character_quest_receipt_effects_shape';
    ALTER TABLE game_character_quest_receipts DROP CONSTRAINT game_character_quest_receipt_effects_shape;
    EXECUTE 'ALTER TABLE game_character_quest_receipts ADD CONSTRAINT game_character_quest_receipt_effects_shape CHECK (('
        || body || $shape$) OR (
            cause_kind = 'command' AND NOT completes
            AND quest_key = 'oteryn:quest.blood_brothers_quest'
            AND transition_key = 'oteryn:quest-npc/blood_brothers/julius/replace-map'
            AND cardinality(track_keys) = 0 AND cardinality(values_before) = 0
            AND cardinality(values_after) = 0))$shape$;
END $migration$;

-- Keep the original identities while releasing the unminted claim.
ALTER TABLE game_reward_claim_mint_reservations
    ADD COLUMN retired boolean NOT NULL DEFAULT false;
GRANT UPDATE (retired) ON game_reward_claim_mint_reservations TO oteryn_game_runtime;

DO $migration$
DECLARE
    body text := pg_get_functiondef('game_reward_claim_mint_reservation_guard()'::regprocedure);
    anchor text := '    IF TG_OP = ''UPDATE'' AND NEW.work_units_used = OLD.work_units_used + 1';
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'reward reservation guard layout changed';
    END IF;
    EXECUTE replace(body, anchor, $patch$
    IF TG_RELID = 'game_reward_claim_mint_reservations'::regclass AND TG_OP = 'UPDATE' THEN
        IF OLD.retired THEN
            RAISE EXCEPTION 'reward reservation is retired' USING ERRCODE = '23514';
        END IF;
        IF NEW.retired
           AND (to_jsonb(NEW) - 'retired') = (to_jsonb(OLD) - 'retired')
           AND NOT EXISTS (
               SELECT 1 FROM game_reward_claim_mint_receipts r
               WHERE r.game_session_id = OLD.game_session_id AND r.command_id = OLD.command_id
           ) THEN
            RETURN NEW;
        END IF;
    END IF;
$patch$ || anchor);
END $migration$;
