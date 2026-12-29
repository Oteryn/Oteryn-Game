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

DO $migration$
DECLARE
    body text := pg_get_functiondef('game_quest_reward_value_only_complete()'::regprocedure);
    anchor text := '    IF cardinality(NEW.track_keys)<>0 OR NEW.completes THEN RETURN NULL; END IF;';
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'value-only quest receipt guard layout changed';
    END IF;
    -- The NPC item completion guard proves the exact mint linked by this source.
    EXECUTE replace(body, anchor, anchor || $patch$
    IF NEW.transition_key = 'oteryn:quest-npc/blood_brothers/julius/replace-map' THEN
        IF NEW.quest_key = 'oteryn:quest.blood_brothers_quest' AND NEW.cause_kind = 'command'
           AND NEW.created_xact_id = pg_current_xact_id()
           AND EXISTS (
                SELECT 1 FROM game_quest_npc_item_sources s
                WHERE s.character_id = NEW.character_id AND s.cause_id = NEW.cause_id
                  AND s.cause_ordinal = NEW.cause_ordinal AND s.transition_key = NEW.transition_key
                  AND s.created_xact_id = pg_current_xact_id() AND s.mint_transaction_id IS NOT NULL
                  AND s.plan->'take' = '[]'::jsonb
                  AND s.plan #>> '{give,item}' = 'oteryn:item.tibia.i8200'
                  AND s.plan #>> '{give,count}' = '1'
           ) THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'Julius replacement lacks exact same-transaction map mint' USING ERRCODE='23514';
    END IF;
$patch$);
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
