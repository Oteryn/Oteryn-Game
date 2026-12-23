-- Hidden Threats polishes a carried stone with a selected tool: the callback debits
-- the target stone, not the tool (writer `quest_world_callback.rs`, effect
-- `carried_target_transform`; Crystal 201189f8 items.xml:51735-51760). The selected
-- tool guard (2253, 4325, 5220) required every carried debit to be the tool or a
-- declared material, so no player could polish or merge. The declared target is now
-- admitted as well: the item the action named, transformed exactly as declared,
-- next to a tool that is another item. A reusable tool must have its retained read of
-- this very callback and context. The ingress bytes are bounded here as for a tool.
DO $quest_carried_target$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_selected_world_tool_admit()'::regprocedure);
    anchor CONSTANT TEXT := $anchor$ IF consumption_proof #> '{context,selected_tool,source}' IS DISTINCT FROM source_bytes$anchor$;
    admitted CONSTANT TEXT := $admitted$ IF jsonb_typeof(consumption_proof #> '{callback,effects,carried_target_transform}')='object'
  AND consumption_proof #>> '{callback,trigger}'='use'
  AND consumption_proof #>> '{callback,requires_world_admission}'='true'
  AND NEW.quantity=1
  AND NEW.before_item->>'definition_production_key'=consumption_proof #>> '{callback,effects,carried_target_transform,from}'
  AND NEW.replacement=consumption_proof #>> '{callback,effects,carried_target_transform,to}'
  AND consumption_proof #> '{context,selected_tool,recipe_target}'=source_bytes
  AND jsonb_typeof(consumption_proof #> '{context,selected_tool,source}')='array'
  AND consumption_proof #> '{context,selected_tool,source}'<>source_bytes
  AND (CASE WHEN jsonb_typeof(consumption_proof #> '{context,selected_tool,intent}')='array'
   THEN jsonb_array_length(consumption_proof #> '{context,selected_tool,intent}') BETWEEN 1 AND 4096
    AND NOT EXISTS(SELECT 1 FROM jsonb_array_elements(consumption_proof #> '{context,selected_tool,intent}') part(value)
     WHERE CASE WHEN part.value::TEXT ~ '^[0-9]{1,3}$' THEN part.value::TEXT::INTEGER NOT BETWEEN 0 AND 255 ELSE true END)
   ELSE false END)
  AND (consumption_proof #>> '{callback,item_on_target,reusable}' IS DISTINCT FROM 'true' OR EXISTS (
   SELECT 1 FROM game_quest_world_tool_reads r
   WHERE (r.character_id,r.cause_id,r.cause_ordinal,r.transition_key)
     = (NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
    AND r.created_xact_id=pg_current_xact_id()
    AND r.item_instance_id<>NEW.item_instance_id
    AND convert_from(r.proof,'UTF8')::JSONB->'context'=consumption_proof->'context'
    AND convert_from(r.proof,'UTF8')::JSONB->'callback'=consumption_proof->'callback'
  ))
 THEN RETURN NEW; END IF;
$admitted$;
BEGIN
    IF strpos(body, admitted) > 0 THEN
        RETURN;
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Selected World tool consumption guard changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, admitted || anchor);
END $quest_carried_target$;
