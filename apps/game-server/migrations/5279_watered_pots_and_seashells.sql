-- The watering can replaces a flower pot by its next form, and that form starts the donor's
-- drying chain. The large seashell joins the map objects that a bare USE opens.

-- What a pot becomes when nobody waters it (event_planting::pot_decays holds the same table).
-- NULL is a withered plant that disappears. No row: the pot lasts.
CREATE FUNCTION game_watered_pot_dries(p_item BIGINT)
RETURNS TABLE(target_item BIGINT, after_ms BIGINT) LANGUAGE sql IMMUTABLE AS $$
 SELECT d.target,d.delay FROM (VALUES
  (316::bigint,324::bigint,72000000::bigint),(321,329,72000000),(324,330,72000000),
  (329,306,72000000),(330,306,72000000),(14032,306,72000000),
  (325,NULL,72000000),(326,NULL,72000000),(327,NULL,72000000),(328,NULL,72000000),
  (9071,NULL,72000000),(9072,NULL,72000000),
  (331,332,72000000),(333,334,72000000),(335,336,72000000),(337,338,72000000),
  (339,340,72000000),(341,342,72000000),(343,344,72000000),(345,346,72000000),
  (9069,9070,72000000),(9073,9074,72000000),(9075,9076,72000000),(9077,9078,72000000),
  (14030,14031,72000000),(14031,14032,72000000),
  (332,325,72000000),(334,326,72000000),(336,327,72000000),(338,328,72000000),
  (340,325,259200000),(342,326,259200000),(344,327,259200000),(346,328,259200000),
  (9070,9071,72000000),(9078,9071,72000000),(9074,9072,72000000),(9076,9072,72000000)
 ) d(item,target,delay) WHERE d.item=p_item
$$;
REVOKE ALL ON FUNCTION game_watered_pot_dries(BIGINT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_watered_pot_dries(BIGINT) TO oteryn_game_runtime;

DO $migration$
DECLARE body TEXT; begin_at INT;
BEGIN
 EXECUTE format('ALTER FUNCTION game_watered_pot_dries(bigint) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 body:=pg_get_functiondef('game_spell_field_temporal_schedule_proven()'::regprocedure);
 begin_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
 IF begin_at=0 THEN RAISE EXCEPTION 'missing Item chain source proof'; END IF;
 -- Only the receipt of the can enters this arm. Every other event timer keeps its own proof.
 EXECUTE overlay(body placing E'BEGIN\n'||$arm$
 IF NEW.event_source_transaction_id IS NOT NULL AND EXISTS(
   SELECT 1 FROM game_item_consume_transform_records w
    WHERE w.transaction_id=NEW.event_source_transaction_id AND w.recipe='oteryn:novelty-item.i650.v1') THEN
  DECLARE r game_item_consume_transform_records%ROWTYPE; output JSONB; chain JSONB; step RECORD;
          item BIGINT; stages INT:=0; elapsed BIGINT:=0; wanted BOOLEAN:=FALSE;
  BEGIN
   SELECT * INTO r FROM game_item_consume_transform_records
     WHERE transaction_id=NEW.event_source_transaction_id AND created_xact_id=pg_current_xact_id();
   IF NOT FOUND OR NEW.source_transaction_id IS NOT NULL OR NEW.source_ordinal<>1
      OR NEW.created_xact_id IS DISTINCT FROM pg_current_xact_id()
      OR NOT r.consume_source OR jsonb_array_length(r.outputs)<>1 THEN
    RAISE EXCEPTION 'watered pot timer requires its own same-XID receipt' USING ERRCODE='23514';
   END IF;
   output:=r.outputs->0;
   chain:=output->'event_decay';
   item:=substring(output->>'key' FROM '^oteryn:item\.tibia\.i([0-9]{1,9})$')::bigint;
   -- Walk the authored chain once. It ends at an empty pot or with the plant gone.
   LOOP
    SELECT * INTO step FROM game_watered_pot_dries(item);
    EXIT WHEN NOT FOUND;
    stages:=stages+1;
    IF stages<=NEW.source_stage THEN elapsed:=elapsed+step.after_ms; END IF;
    IF stages=NEW.source_stage THEN
     wanted:=NEW.definition_production_key='oteryn:item.tibia.i'||item
       AND NEW.duration_millis=step.after_ms
       AND NEW.target_production_key IS NOT DISTINCT FROM 'oteryn:item.tibia.i'||step.target_item;
    END IF;
    item:=step.target_item;
   END LOOP;
   IF wanted IS NOT TRUE OR jsonb_typeof(chain) IS DISTINCT FROM 'array'
      OR jsonb_array_length(chain)<>stages
      OR (SELECT count(*) FROM game_spell_field_temporal_schedules WHERE item_instance_id=NEW.item_instance_id)<>stages
      OR (output->>'item')::uuid IS DISTINCT FROM NEW.item_instance_id
      OR (output->>'count')::int IS DISTINCT FROM 1
      OR decode(output->>'event_content_digest','hex') IS DISTINCT FROM NEW.content_digest
      OR NOT EXISTS(SELECT 1 FROM game_item_instances i WHERE i.item_instance_id=NEW.item_instance_id
          AND i.minted_transaction_id=r.transaction_id AND i.world_id=r.world_id AND i.lifecycle=1 AND i.quantity=1
          AND i.definition_production_key=output->>'key' AND i.definition_revision_ref=output->>'revision') THEN
    RAISE EXCEPTION 'watered pot timer differs from the authored chain' USING ERRCODE='23514';
   END IF;
   IF NEW.definition_family<>'Item' OR NEW.definition_revision IS DISTINCT FROM output->>'revision'
      OR NEW.target_family IS DISTINCT FROM (CASE WHEN NEW.target_production_key IS NOT NULL THEN 'Item' END)
      OR NEW.target_revision IS DISTINCT FROM (CASE WHEN NEW.target_production_key IS NOT NULL THEN output->>'revision' END)
      OR NEW.expires_at_unix_ms IS DISTINCT FROM r.occurred_at+elapsed
      OR chain->(NEW.source_stage-1) IS DISTINCT FROM jsonb_build_object(
          'definition',jsonb_build_object('family',NEW.definition_family,'key',NEW.definition_production_key,'revision',NEW.definition_revision),
          'duration_millis',NEW.duration_millis,
          'target',CASE WHEN NEW.target_production_key IS NOT NULL THEN
             jsonb_build_object('family',NEW.target_family,'key',NEW.target_production_key,'revision',NEW.target_revision) END,
          'blocks_movement',NEW.blocks_movement,'blocks_projectile',NEW.blocks_projectile,
          'immovable_block_solid',NEW.immovable_block_solid) THEN
    RAISE EXCEPTION 'watered pot stage differs from its receipt' USING ERRCODE='23514';
   END IF;
   RETURN NULL;
  END;
 END IF;
$arm$ from begin_at for 5);
END $migration$;

-- Crystal data/scripts/actions/objects/large_seashell.lua: 197 opens to 198 for twenty hours. A
-- pearl always falls on the tile of the player. An outcome without a pearl has only the
-- terrain receipt, as a flower without a seed.
DO $migration$
DECLARE name TEXT; body TEXT; anchor TEXT;
BEGIN
 SELECT conname INTO STRICT name FROM pg_constraint
  WHERE conrelid='game_map_harvest_records'::regclass AND contype='c'
    AND pg_get_constraintdef(oid) LIKE '%13842%';
 EXECUTE format('ALTER TABLE game_map_harvest_records DROP CONSTRAINT %I',name);
 ALTER TABLE game_map_harvest_records ADD CONSTRAINT game_map_harvest_rule CHECK(
  (before_item_id,after_item_id,output_key,output_quantity) IN (
   (3699,3700,'oteryn:item.tibia.i3588',3),(13842,13843,'oteryn:item.tibia.i13844',1),
   (197,198,'oteryn:item.tibia.i281',1),(197,198,'oteryn:item.tibia.i282',1))),
  ADD CONSTRAINT game_map_harvest_seashell_ground CHECK(before_item_id<>197 OR parent_item_instance_id IS NULL);
 body:=pg_get_functiondef('game_map_harvest_complete(uuid)'::regprocedure);
 anchor:='OR (r.before_item_id=13842 AND s.decay_states=';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'map harvest proof layout changed';
 END IF;
 EXECUTE replace(body,anchor,'OR (r.before_item_id=197 AND s.decay_states=ARRAY[197]::bigint[]'
  ||' AND s.decay_delays=ARRAY[72000000]::bigint[]) '||anchor);
END $migration$;

-- The receipt of the last opened shell is the only record of the twenty hours.
CREATE INDEX game_terrain_tool_seashell_character_time
 ON game_terrain_tool_receipts(character_id, committed_at DESC)
 WHERE transformed_item_id = 198;
