CREATE OR REPLACE FUNCTION game_quest_selected_world_tool_admit() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE consumption_proof JSONB; source_bytes JSONB;
BEGIN
 consumption_proof:=convert_from(NEW.proof,'UTF8')::JSONB;
 IF NEW.location_kind='ground' OR consumption_proof #>> '{callback,item_on_target,selected_instance}' IS DISTINCT FROM 'true' THEN
  RETURN NEW;
 END IF;
 -- Retained tools have an atomic read proof. Only their declared carried
 -- materials may debit separately from the selected instance.
 IF consumption_proof #>> '{callback,item_on_target,reusable}'='true'
  AND NEW.replacement IS NULL
  AND EXISTS (
   SELECT 1 FROM game_quest_world_tool_reads r
   WHERE (r.character_id,r.cause_id,r.cause_ordinal,r.transition_key)
     = (NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
    AND r.created_xact_id=pg_current_xact_id()
    AND r.item_instance_id<>NEW.item_instance_id
    AND convert_from(r.proof,'UTF8')::JSONB->'context'=consumption_proof->'context'
    AND convert_from(r.proof,'UTF8')::JSONB->'callback'=consumption_proof->'callback'
  )
  AND EXISTS (
   SELECT 1 FROM jsonb_array_elements(coalesce(consumption_proof #> '{callback,effects,carried_inputs}','[]'::JSONB)) AS material
   WHERE material->>'item'=NEW.before_item->>'definition_production_key'
    AND NEW.quantity BETWEEN 1 AND (material->>'count')::INTEGER
  )
 THEN RETURN NEW; END IF;
 SELECT jsonb_agg(get_byte(uuid_send(NEW.item_instance_id),n) ORDER BY n) INTO source_bytes FROM generate_series(0,15) bytes(n);
 IF consumption_proof #> '{context,selected_tool,source}' IS DISTINCT FROM source_bytes
  OR jsonb_typeof(consumption_proof #> '{context,selected_tool,intent}') IS DISTINCT FROM 'array'
  OR jsonb_array_length(consumption_proof #> '{context,selected_tool,intent}') NOT BETWEEN 1 AND 4096
  OR consumption_proof #>> '{callback,trigger}' IS DISTINCT FROM 'use'
  OR consumption_proof #>> '{callback,requires_world_admission}' IS DISTINCT FROM 'true'
  OR consumption_proof #>> '{callback,item_on_target,reusable}'='true'
 THEN RAISE EXCEPTION 'selected World tool differs from its carried consumption' USING ERRCODE='23514'; END IF;
 IF EXISTS(SELECT 1 FROM jsonb_array_elements(consumption_proof #> '{context,selected_tool,intent}') part(value)
   WHERE CASE WHEN part.value::TEXT ~ '^[0-9]{1,3}$' THEN part.value::TEXT::INTEGER NOT BETWEEN 0 AND 255 ELSE true END)
 THEN RAISE EXCEPTION 'selected World tool lacks bounded ingress bytes' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
DO $migration$ BEGIN
 EXECUTE format('ALTER FUNCTION game_quest_selected_world_tool_admit() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
