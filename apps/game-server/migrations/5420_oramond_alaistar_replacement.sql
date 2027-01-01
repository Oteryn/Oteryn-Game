-- Alaistar replaces one missing potion without changing Merlay's letter progress.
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
            AND quest_key = 'oteryn:quest.oramond_quest'
            AND transition_key = 'oteryn:quest-npc/oramond_quest/alaistar/merlay-lost'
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
    IF NEW.transition_key = 'oteryn:quest-npc/oramond_quest/alaistar/merlay-lost' THEN
        IF NEW.quest_key = 'oteryn:quest.oramond_quest' AND NEW.cause_kind = 'command'
           AND NEW.created_xact_id = pg_current_xact_id()
           AND EXISTS (
                SELECT 1 FROM game_quest_npc_item_sources s
                WHERE s.character_id = NEW.character_id AND s.cause_id = NEW.cause_id
                  AND s.cause_ordinal = NEW.cause_ordinal AND s.transition_key = NEW.transition_key
                  AND s.created_xact_id = pg_current_xact_id() AND s.mint_transaction_id IS NOT NULL
                  AND s.plan->'take' = '[]'::jsonb
                  AND s.plan->>'npc' = 'oteryn:npc.alaistar'
                  AND s.plan->>'quest' = NEW.quest_key
                  AND s.plan->'tracks' = '[]'::jsonb
                  AND s.plan->'give' = '{"item":"oteryn:item.tibia.i21154","count":1}'::jsonb
           ) THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'Alaistar replacement lacks exact same-transaction potion mint' USING ERRCODE='23514';
    END IF;
$patch$);
END $migration$;
