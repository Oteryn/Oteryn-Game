-- A shared ritual draws once whether its reusable tool breaks: Yakchal's frozen
-- starlight is spent in one of `consume_one_in` rituals (Crystal 201189f8
-- actions_yakchal.lua) and otherwise leaves a retained-tool read. Migration 4325
-- refuses every debit of a selected reusable tool, so the spending draw could
-- never commit. A debit is now also admitted when the callback declares a shared
-- ritual, the debit is exactly its one tool without a replacement, and the same
-- action holds no retained read. Every other reusable tool stays refused.
DO $quest_ritual_consumed_tool$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_selected_world_tool_admit()'::regprocedure);
    anchor CONSTANT TEXT :=
        $anchor$OR consumption_proof #>> '{callback,item_on_target,reusable}'='true'$anchor$;
    replacement CONSTANT TEXT := $replacement$OR (consumption_proof #>> '{callback,item_on_target,reusable}'='true'
   AND (jsonb_typeof(consumption_proof #> '{callback,effects,shared_ritual}')='object'
    AND consumption_proof #>> '{callback,item_on_target,count}'='1'
    AND NEW.quantity=1 AND NEW.replacement IS NULL
    AND NEW.before_item->>'definition_production_key'=consumption_proof #>> '{callback,item_on_target,item}'
    AND NOT EXISTS (
     SELECT 1 FROM game_quest_world_tool_reads r
     WHERE (r.character_id,r.cause_id,r.cause_ordinal,r.transition_key)
      = (NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
    )) IS NOT TRUE)$replacement$;
BEGIN
    IF strpos(body, replacement) > 0 THEN
        RETURN;
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Selected World tool consumption guard changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, replacement);
END $quest_ritual_consumed_tool$;
