-- Check the subtype against the locked physical instance before retiring it.
DO $migration$
DECLARE body TEXT; needle TEXT:='NEW.created_xact_id:=pg_current_xact_id();';
BEGIN
 body:=pg_get_functiondef('game_quest_callback_admit()'::regprocedure);
 -- The original Ground arm ends in this suffix. Other custody arms return earlier.
 needle:=needle||E'\n RETURN NEW;\nEND';
 IF (length(body)-length(replace(body,needle,'')))/length(needle)<>1 THEN
  RAISE EXCEPTION 'missing or ambiguous quest ground offering arm';
 END IF;
 EXECUTE replace(body,needle,$arm$
 IF (convert_from(NEW.proof,'UTF8')::jsonb #>> '{callback,effects,offering_fluid_subtype}') IS NOT NULL
   AND NOT EXISTS (
     SELECT 1 FROM game_item_fluid_states f
     CROSS JOIN LATERAL jsonb_array_elements(convert_from(NEW.proof,'UTF8')::jsonb #> '{callback,offerings}') o
     WHERE f.item_instance_id=NEW.item_instance_id
       AND to_jsonb(f.fluid_subtype)=convert_from(NEW.proof,'UTF8')::jsonb #> '{callback,effects,offering_fluid_subtype}'
       AND o->>'item'=i.definition_production_key
       AND o->'count'=to_jsonb(NEW.quantity)
       AND NEW.quantity=1 AND i.quantity=1
   )
 THEN RAISE EXCEPTION 'quest offering lacks its declared fluid subtype' USING ERRCODE='23514'; END IF;
 NEW.created_xact_id:=pg_current_xact_id();
 RETURN NEW;
END$arm$);
END $migration$;
