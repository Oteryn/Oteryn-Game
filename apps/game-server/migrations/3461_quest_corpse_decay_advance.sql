-- Crystal ItemType decay chains. Preserve the existing stage and retirement owner.
DO $source$
DECLARE body TEXT; anchor CONSTANT TEXT := 'WHEN ''oteryn:item.tibia.i54678'' THEN';
BEGIN
 body:=pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'corpse registry anchor changed';
 END IF;
 EXECUTE replace(body,anchor,
  'WHEN ''oteryn:item.tibia.i9001'' THEN ARRAY[9001,9002,9003,9004]
   WHEN ''oteryn:item.tibia.i11675'' THEN ARRAY[11675,11676,11677,11678] '||anchor);
 IF game_source_corpse_durations_v1('oteryn:item.tibia.i9001') IS DISTINCT FROM ARRAY[10000,300000,300000,60000]::BIGINT[]
    OR game_source_corpse_durations_v1('oteryn:item.tibia.i11675') IS DISTINCT FROM ARRAY[10000,300000,300000,60000]::BIGINT[] THEN
  RAISE EXCEPTION 'quest corpse chain durations differ from donor';
 END IF;
END $source$;

ALTER TABLE game_quest_corpse_samples ADD COLUMN decay_transaction_id UUID UNIQUE
 REFERENCES game_spell_field_temporal_receipts(transaction_id) DEFERRABLE INITIALLY DEFERRED;

-- Only a same-transaction retained-tool sample may advance a native corpse before
-- the ordinary timer. The existing temporal guards still prove custody and successor.
CREATE FUNCTION game_quest_corpse_early_decay(
 r game_spell_field_temporal_receipts, p game_spell_field_temporal_schedules
) RETURNS BOOLEAN LANGUAGE sql STABLE STRICT AS $$
 SELECT r.custody_kind=1 AND r.instance_id IS NULL AND p.source_ordinal=0
  AND p.target_family='Item'
  AND EXISTS (
   SELECT 1 FROM game_quest_corpse_samples c
   JOIN game_quest_reward_sources s USING(character_id,cause_id,cause_ordinal,transition_key)
   WHERE c.decay_transaction_id=r.transaction_id AND c.corpse_item=r.item_instance_id
    AND (c.world_id,c.channel_id,c.scope_generation)=(r.world_id,r.channel_id,r.ownership_generation)
    AND (c.before_item->>'state_revision')::numeric=r.state_revision_before
    AND (c.before_ground->>'stack_ordinal')::bigint=r.source_stack_ordinal
    AND c.before_item->>'minted_transaction_id'=p.source_transaction_id::text
    AND c.before_item->>'definition_production_key'=p.definition_production_key
    AND c.created_xact_id=pg_current_xact_id() AND s.created_xact_id=c.created_xact_id
    AND s.plan #>> '{corpse_target,advance_decay}'='true'
  )
$$;

CREATE FUNCTION game_quest_apply_corpse_decay(sample game_quest_corpse_samples, plan JSONB)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE p game_spell_field_temporal_schedules%ROWTYPE;
        receipt game_spell_field_temporal_receipts%ROWTYPE;
        audit BYTEA;
BEGIN
 -- The sample owner still holds the item and Ground locks, and has already
 -- verified age, mint provenance, appearance, adjacency and both snapshots.
 IF NOT EXISTS(
  SELECT 1 FROM game_quest_callback_carried(sample.character_id,sample.world_id) carried
  JOIN game_item_instances i ON i.item_instance_id=carried.item
  WHERE i.item_instance_id=sample.source_item AND i.lifecycle=1 AND i.quantity=1
   AND i.definition_family='Item' AND i.definition_production_key=plan->>'carried_item'
   AND carried.kind IN ('container','nested')
 ) OR plan->'take' IS DISTINCT FROM '[]'::jsonb THEN
  RAISE EXCEPTION 'corpse decay lacks its retained tool' USING ERRCODE='23514';
 END IF;
 SELECT stage.* INTO STRICT p FROM game_spell_field_temporal_schedules stage
 WHERE stage.item_instance_id=sample.corpse_item AND stage.source_ordinal=0
  AND stage.source_transaction_id=(sample.before_item->>'minted_transaction_id')::UUID
  AND stage.definition_production_key=sample.before_item->>'definition_production_key'
  AND stage.definition_revision=sample.before_item->>'definition_revision_ref'
  AND stage.target_family='Item'
  AND stage.expires_at_unix_ms>floor(extract(epoch FROM transaction_timestamp())*1000)::BIGINT
  AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_receipts done
   WHERE done.item_instance_id=stage.item_instance_id AND done.source_stage=stage.source_stage);

 INSERT INTO game_spell_field_temporal_receipts(
  transaction_id,event_id,item_instance_id,source_stage,world_id,channel_id,
  ownership_generation,state_revision_before,quantity_before,occurred_at_unix_ms,
  custody_kind,source_stack_ordinal
 ) VALUES (
  sample.decay_transaction_id,game_character_uuid_v7(),sample.corpse_item,p.source_stage,
  sample.world_id,sample.channel_id,sample.scope_generation,
  (sample.before_item->>'state_revision')::numeric,1,
  floor(extract(epoch FROM statement_timestamp())*1000)::bigint,1,
  (sample.before_ground->>'stack_ordinal')::bigint
 ) RETURNING * INTO receipt;
 UPDATE game_item_instances SET definition_production_key=p.target_production_key,
  definition_revision_ref=p.target_revision,last_transaction_id=receipt.transaction_id
 WHERE item_instance_id=sample.corpse_item AND state_revision=receipt.state_revision_before;
 IF NOT FOUND THEN RAISE EXCEPTION 'sampled corpse changed' USING ERRCODE='23514'; END IF;
 audit:=convert_to(jsonb_build_object('receipt',game_spell_field_temporal_receipt_json(receipt),
                                      'schedule',to_jsonb(p))::text,'UTF8');
 INSERT INTO game_spell_field_temporal_audit(event_id,transaction_id,envelope,envelope_sha256)
 VALUES(receipt.event_id,receipt.transaction_id,audit,sha256(audit));
END $$;

DO $guards$
DECLARE body TEXT; f TEXT; r TEXT; anchor TEXT;
BEGIN
 FOREACH f IN ARRAY ARRAY['game_spell_field_temporal_capture','game_spell_field_temporal_receipt_proven'] LOOP
  r:=CASE WHEN f='game_spell_field_temporal_capture' THEN 'r' ELSE 'NEW' END;
  body:=pg_get_functiondef((f||'()')::regprocedure);
  anchor:=r||'.occurred_at_unix_ms<p.expires_at_unix_ms';
  IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
   RAISE EXCEPTION 'corpse temporal deadline guard changed: %',f;
  END IF;
  EXECUTE replace(body,anchor,format('(%s AND NOT game_quest_corpse_early_decay(%s,p))',anchor,r));
 END LOOP;

 body:=pg_get_functiondef('game_item_instance_guard()'::regprocedure);
 anchor:='r.occurred_at_unix_ms>=p.expires_at_unix_ms';
 -- The first occurrence belongs to field chains. The following, unary
 -- Item-timer branch uses a different receipt type and stays unchanged.
 IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'Item instance timer guard changed'; END IF;
 EXECUTE overlay(body placing
  '(r.occurred_at_unix_ms>=p.expires_at_unix_ms OR game_quest_corpse_early_decay(r,p))'
  from position(anchor IN body) for length(anchor));

 body:=pg_get_functiondef('game_quest_corpse_sample_complete()'::regprocedure);
 anchor:=' IF NOT EXISTS(SELECT 1 FROM game_item_instances i';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'corpse sample freshness guard changed';
 END IF;
 body:=replace(body,anchor,$arm$
 IF (sample_row.decay_transaction_id IS NOT NULL)
    IS DISTINCT FROM COALESCE(source_row.plan #>> '{corpse_target,advance_decay}'='true',false)
 THEN RAISE EXCEPTION 'corpse sample decay differs from quest source' USING ERRCODE='23514'; END IF;
 -- The reward source is inserted before the sample and owns the advance.
 IF sample_row.decay_transaction_id IS NOT NULL AND TG_TABLE_NAME='game_quest_corpse_samples'
 THEN RETURN NULL; END IF;
$arm$||anchor);
 anchor:=' SELECT * INTO input_row FROM game_quest_callback_consumptions c';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'corpse sample carried guard changed';
 END IF;
 EXECUTE replace(body,anchor,$arm$
 IF sample_row.decay_transaction_id IS NOT NULL THEN
  PERFORM game_quest_apply_corpse_decay(sample_row,source_row.plan);
  RETURN NULL;
 END IF;
$arm$||anchor);
 EXECUTE format('ALTER FUNCTION game_quest_corpse_early_decay(game_spell_field_temporal_receipts,game_spell_field_temporal_schedules) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_quest_apply_corpse_decay(game_quest_corpse_samples,jsonb) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $guards$;
REVOKE ALL ON FUNCTION game_quest_corpse_early_decay(game_spell_field_temporal_receipts,game_spell_field_temporal_schedules),
 game_quest_apply_corpse_decay(game_quest_corpse_samples,jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_corpse_early_decay(game_spell_field_temporal_receipts,game_spell_field_temporal_schedules) TO oteryn_game_runtime;
