-- The immutable offering proof also seals the fresh output and its exact Ground cell.
CREATE FUNCTION game_quest_portable_output_matches(i game_item_instances, g game_item_ground_locations)
RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
 SELECT EXISTS (
   SELECT 1 FROM game_quest_callback_consumptions c
   CROSS JOIN LATERAL (SELECT convert_from(c.proof,'UTF8')::jsonb AS proof) p
   WHERE c.transaction_id=i.minted_transaction_id
     AND c.created_xact_id=pg_current_xact_id() AND c.location_kind='ground' AND c.quantity=1
     AND p.proof #> '{callback,effects,scene,portable_output}' = 'true'::jsonb
     AND p.proof->'portable_output'->>'item'=i.item_instance_id::text
     AND p.proof->'portable_output'->>'definition'=i.definition_production_key
     AND p.proof->'portable_output'->>'revision'=i.definition_revision_ref
     AND i.definition_family='Item' AND i.lifecycle=1 AND i.quantity=1
     AND i.state_revision=1 AND i.last_transaction_id IS NULL
     AND g.item_instance_id=i.item_instance_id AND g.world_id=i.world_id
     AND g.corpse_ref=convert_to('OTERYN_ITEM_LOOP_DROP/v1:','UTF8') || uuid_send(i.item_instance_id)
     AND to_jsonb(g)-ARRAY['item_instance_id','corpse_ref','stack_ordinal']
          = c.before_ground-ARRAY['item_instance_id','corpse_ref','stack_ordinal']
 )
$$;

CREATE FUNCTION game_quest_portable_output_complete() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
DECLARE output UUID;
BEGIN
 output := (convert_from(NEW.proof,'UTF8')::jsonb #>> '{portable_output,item}')::uuid;
 IF output IS NOT NULL AND NOT EXISTS (
   SELECT 1 FROM game_item_instances i
   JOIN game_item_ground_locations g USING(item_instance_id,world_id)
   WHERE i.item_instance_id=output AND game_quest_portable_output_matches(i,g)
 ) THEN
   RAISE EXCEPTION 'incomplete quest portable Ground output' USING ERRCODE='23514';
 END IF;
 RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER game_quest_portable_output_complete
AFTER INSERT ON game_quest_callback_consumptions DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW WHEN (NEW.location_kind='ground')
EXECUTE FUNCTION game_quest_portable_output_complete();

DO $migration$
DECLARE name TEXT; body TEXT; arm TEXT; begin_at INT;
BEGIN
 FOREACH name IN ARRAY ARRAY['game_item_ground_insertion_guard','game_item_mint_consistency_guard'] LOOP
   body := pg_get_functiondef((name||'()')::regprocedure);
   begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
   IF begin_at=0 THEN RAISE EXCEPTION 'unexpected Ground output proof body: %',name; END IF;
   IF name='game_item_ground_insertion_guard' THEN
     arm := $arm$
     IF EXISTS(SELECT 1 FROM game_item_instances i WHERE i.item_instance_id=NEW.item_instance_id
          AND game_quest_portable_output_matches(i,NEW)) THEN RETURN NULL; END IF;
$arm$;
   ELSE
     arm := $arm$
     IF EXISTS(SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=NEW.item_instance_id
          AND game_quest_portable_output_matches(NEW,g)) THEN RETURN NULL; END IF;
$arm$;
   END IF;
   EXECUTE overlay(body placing E'BEGIN\n'||arm from begin_at for 5);
 END LOOP;
 EXECUTE format('ALTER FUNCTION game_quest_portable_output_matches(game_item_instances,game_item_ground_locations) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_quest_portable_output_complete() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END
$migration$;

REVOKE ALL ON FUNCTION game_quest_portable_output_matches(game_item_instances,game_item_ground_locations) FROM PUBLIC;
REVOKE ALL ON FUNCTION game_quest_portable_output_complete() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_portable_output_matches(game_item_instances,game_item_ground_locations) TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_quest_portable_output_complete() TO oteryn_game_runtime;
