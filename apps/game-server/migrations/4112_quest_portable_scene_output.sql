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
-- A shared encounter offering buys a Channel contribution without changing quest tracks.
-- Admit empty effects only for this callback family and require its selected BURN proof.
DO $migration$
DECLARE
    predicate TEXT;
    body TEXT;
    needle CONSTANT TEXT := 'IF cardinality(NEW.track_keys)<>0 OR NEW.completes THEN RETURN NULL; END IF;';
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT predicate FROM pg_constraint
    WHERE conrelid = 'game_character_quest_receipts'::regclass
      AND conname = 'game_character_quest_receipt_effects_shape';
    ALTER TABLE game_character_quest_receipts DROP CONSTRAINT game_character_quest_receipt_effects_shape;
    EXECUTE 'ALTER TABLE game_character_quest_receipts ADD CONSTRAINT game_character_quest_receipt_effects_shape CHECK (('
        || predicate || $shape$) OR (
            (transition_key LIKE 'oteryn:quest-callback/shared-offering/%' OR (transition_key = 'oteryn:quest-callback/ice-islands/awaken-yakchal' AND quest_key = 'oteryn:quest.the_ice_islands_quest')) AND cause_kind = 'use'
            AND NOT completes AND cardinality(track_keys) = 0
            AND cardinality(values_before) = 0 AND cardinality(values_after) = 0
            AND level_after = level_before AND experience_after = experience_before))$shape$;

    body := pg_get_functiondef('game_quest_reward_value_only_complete()'::regprocedure);
    IF (length(body) - length(replace(body, needle, ''))) / length(needle) <> 1 THEN
        RAISE EXCEPTION 'missing or ambiguous canonical value-only quest guard';
    END IF;
    body := replace(body, needle, needle || $arm$
    -- A successful ritual can retain the selected item, leaving no consumption row.
    IF NEW.transition_key = 'oteryn:quest-callback/ice-islands/awaken-yakchal'
       AND NEW.quest_key = 'oteryn:quest.the_ice_islands_quest'
       AND NEW.cause_kind = 'use' AND NEW.created_xact_id = pg_current_xact_id()
       AND NEW.level_after = NEW.level_before AND NEW.experience_after = NEW.experience_before
    THEN RETURN NULL; END IF;
    IF NEW.transition_key LIKE 'oteryn:quest-callback/shared-offering/%' THEN
        IF NEW.cause_kind = 'use' AND NEW.created_xact_id = pg_current_xact_id()
           AND NEW.level_after = NEW.level_before AND NEW.experience_after = NEW.experience_before
           AND EXISTS (
                SELECT 1 FROM game_quest_callback_consumptions p
                CROSS JOIN LATERAL (SELECT convert_from(p.proof, 'UTF8')::jsonb AS data) proof
                WHERE p.character_id = NEW.character_id AND p.cause_id = NEW.cause_id
                  AND p.cause_ordinal = NEW.cause_ordinal AND p.transition_key = NEW.transition_key
                  AND p.created_xact_id = pg_current_xact_id()
                  AND p.quantity = 1 AND p.replacement IS NULL
                  AND p.location_kind IN ('container', 'nested', 'backpack', 'equipment')
                  AND p.before_item->>'definition_family' = 'Item'
                  AND proof.data #>> '{callback,key}' = NEW.transition_key
                  AND proof.data #>> '{callback,quest}' = NEW.quest_key
                  AND proof.data #>> '{callback,trigger}' = 'use'
                  AND proof.data #>> '{callback,requires_world_admission}' = 'true'
                  AND proof.data #>> '{callback,item_on_target,selected_instance}' = 'true'
                  AND jsonb_typeof(proof.data #> '{callback,effects,encounter,timing,shared_offerings}') = 'object'
                  AND proof.data #> '{context,selected_tool,source}' = to_jsonb(ARRAY(
                      SELECT get_byte(uuid_send(p.item_instance_id), byte)
                      FROM generate_series(0, 15) AS bytes(byte) ORDER BY byte
                  ))
                  AND (proof.data #>> '{callback,item_on_target,item}' = p.before_item->>'definition_production_key'
                       OR (proof.data #> '{callback,item_on_target,alternatives}') ? (p.before_item->>'definition_production_key'))
           )
        THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'shared encounter offering lacks same-transaction selected input' USING ERRCODE = '23514';
    END IF;
$arm$);
    EXECUTE body;
END $migration$;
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
