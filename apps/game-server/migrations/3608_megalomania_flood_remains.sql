-- Flood uses the existing Instance Encounter receipt and Ground removal ledger.
DO $$
DECLARE name TEXT; prior TEXT; arm TEXT;
BEGIN
 arm:=$predicate$(cause_kind=2 AND spell_family='Encounter'
  AND spell_production_key='oteryn:encounter.goshnars_megalomania' AND spell_revision='definition-r1'
  AND creature_definition_key IN ('oteryn:creature.goshnar_s_megalomania_purple',
    'oteryn:creature.goshnar_s_megalomania_green','oteryn:creature.goshnar_s_megalomania_blue')
  AND creature_definition_revision='definition-r1'
  AND runtime_scope_kind=2 AND channel_id IS NULL AND instance_id IS NOT NULL AND game_node_is_uuid_v7(instance_id)
  AND num_nonnulls(feroxa_firing_id,feroxa_phase,feroxa_reset_epoch)=0
  AND operation_count BETWEEN 0 AND 323 AND swing_ordinal IS NULL
  AND game_session_id IS NULL AND command_id IS NULL AND character_id IS NULL
  AND cost IS NULL AND cost_binding IS NULL AND caster_lease_generation IS NULL AND caster_placement_digest IS NULL
  AND octet_length(creature_placement)=16 AND creature_placement<>decode(repeat('00',16),'hex')
  AND creature_actor_generation BETWEEN 1 AND 18446744073709551615
  AND creature_occurrence ~ '^megalomania-flood:[0-9]{1,20}$'
  AND octet_length(creature_map_digest)=32 AND creature_map_digest<>decode(repeat('00',32),'hex')
  AND octet_length(creature_frame_digest)=32 AND creature_frame_digest<>decode(repeat('00',32),'hex')
  AND creature_source_body_digest=decode('35b0b54badbe173ffc6db1e67428451c73ae4d0c27eee21c22e4ae54107fd6e0','hex')
  AND octet_length(creature_cast_digest)=32 AND creature_cast_digest<>decode(repeat('00',32),'hex')
  AND convert_from(intent,'UTF8')::jsonb->>'schema'='OTERYN_ENCOUNTER_GROUND_CAUSE/v2'
  AND convert_from(intent,'UTF8')::jsonb->>'runtime_scope_kind'='2'
  AND convert_from(intent,'UTF8')::jsonb->'channel'='null'::jsonb
  AND convert_from(intent,'UTF8')::jsonb->>'instance'=replace(instance_id::text,'-',''))$predicate$;
 FOREACH name IN ARRAY ARRAY['game_spell_item_typed_cause','game_spell_item_exact_runtime_scope'] LOOP
  SELECT pg_get_constraintdef(oid) INTO STRICT prior FROM pg_constraint
   WHERE conrelid='game_spell_item_receipts'::regclass AND conname=name;
  IF left(prior,6)<>'CHECK ' THEN RAISE EXCEPTION 'unexpected scoped source cause shape'; END IF;
  EXECUTE format('ALTER TABLE game_spell_item_receipts DROP CONSTRAINT %I',name);
  EXECUTE format('ALTER TABLE game_spell_item_receipts ADD CONSTRAINT %I CHECK ((%s) OR (%s) IS TRUE)',name,substr(prior,7),arm);
 END LOOP;
END $$;

CREATE FUNCTION game_megalomania_flood_remains_proven() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.cause_kind<>2 OR NEW.spell_production_key<>'oteryn:encounter.goshnars_megalomania' THEN RETURN NULL; END IF;
 IF (SELECT count(DISTINCT l.spatial_position) FROM game_spell_item_lines l
     WHERE l.transaction_id=NEW.transaction_id)<>NEW.operation_count
 OR EXISTS (
  SELECT 1 FROM game_spell_item_lines l
  LEFT JOIN game_item_mint_receipts m USING (item_instance_id)
  WHERE l.transaction_id=NEW.transaction_id AND (
   l.operation_kind=2 AND l.definition_family='Item'
   AND l.definition_production_key='oteryn:item.tibia.i33984' AND l.definition_revision='definition-r1'
   AND l.quantity_before=1 AND l.quantity_after=0
   AND l.destination_parent_item_instance_id IS NULL AND l.source_parent_item_instance_id IS NULL
   AND l.world_id=NEW.world_id AND l.runtime_scope_kind=2 AND l.channel_id IS NULL AND l.instance_id=NEW.instance_id
   AND l.map_revision='sha256:'||encode(NEW.creature_map_digest,'hex')
   AND l.content_revision='sha256:'||encode(NEW.catalog_digest,'hex')
   AND l.placement_context=NEW.creature_frame_digest AND l.created_xact_id=pg_current_xact_id()
   AND octet_length(l.spatial_position)=10 AND substring(l.spatial_position from 9 for 2)=int2send(14::smallint)
   AND substring(l.spatial_position from 1 for 4) BETWEEN int4send(33701) AND int4send(33719)
   AND substring(l.spatial_position from 5 for 4) BETWEEN int4send(31626) AND int4send(31642)
   AND m.death_world_id=NEW.world_id AND m.death_scope_kind=2 AND m.death_instance_id=NEW.instance_id
   AND m.death_scope_ownership_generation=NEW.ownership_generation
   AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
   AND m.loot_table_family=l.definition_family AND m.loot_table_production_key=l.definition_production_key
   AND m.loot_table_revision_ref=l.definition_revision
  ) IS NOT TRUE
 ) THEN
  RAISE EXCEPTION 'Flood can only remove original remains from its own arena' USING ERRCODE='23514';
 END IF;
 RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_megalomania_flood_remains_proven AFTER INSERT ON game_spell_item_receipts
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_megalomania_flood_remains_proven();
DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_megalomania_flood_remains_proven() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_megalomania_flood_remains_proven() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_megalomania_flood_remains_proven() TO oteryn_game_runtime,oteryn_game_control;
