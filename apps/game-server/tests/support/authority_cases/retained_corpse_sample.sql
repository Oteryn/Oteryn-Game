-- 5236: a sampling tool that takes nothing proves its use with the selected carried instance.
-- Runs on a migrated database. The caller sets oteryn.sample_plan to a durable plan without
-- advance_decay and oteryn.cage_plan to one with it.
BEGIN;
CREATE FUNCTION pg_temp.v7(kind INT, n BIGINT) RETURNS UUID LANGUAGE sql IMMUTABLE AS
$$ SELECT (lpad(to_hex(kind),8,'0')||'-0000-7000-8000-'||lpad(to_hex(n),12,'0'))::uuid $$;
SET LOCAL session_replication_role=replica;
INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
SELECT pg_temp.v7(2,n),pg_temp.v7(3,n),pg_temp.v7(1,1),1,1,'r1','r1','r1','r1','Sampler '||chr(64+n) FROM generate_series(1,2) n;
-- 0: backpack. 1, 2: the tool twice. 3: another item. 4: a tool nobody carries. 5: a backpack and
-- 6: a tool of the other actor. 7: the corpse. 8: the other plan's tool.
INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id,last_transaction_id)
SELECT pg_temp.v7(4,n),pg_temp.v7(1,1),'Item',CASE n
  WHEN 0 THEN 'oteryn:item.tibia.i2854' WHEN 5 THEN 'oteryn:item.tibia.i2854' WHEN 3 THEN 'oteryn:item.tibia.i3456'
  WHEN 7 THEN 'oteryn:item.tibia.i'||(current_setting('oteryn.sample_plan')::jsonb #>> '{corpse_target,appearance}')
  WHEN 8 THEN current_setting('oteryn.cage_plan')::jsonb->>'carried_item'
  ELSE current_setting('oteryn.sample_plan')::jsonb->>'carried_item' END,
 'definition-r1',1,1,pg_temp.v7(5,n),pg_temp.v7(5,n)
FROM generate_series(0,8) n;
INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
VALUES(pg_temp.v7(2,1),pg_temp.v7(4,0),pg_temp.v7(1,1),pg_temp.v7(6,0)),(pg_temp.v7(2,2),pg_temp.v7(4,5),pg_temp.v7(1,1),pg_temp.v7(6,5));
INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
SELECT pg_temp.v7(4,n),pg_temp.v7(1,1),pg_temp.v7(2,CASE n WHEN 6 THEN 2 ELSE 1 END),pg_temp.v7(4,CASE n WHEN 6 THEN 5 ELSE 0 END),n,pg_temp.v7(6,n)
FROM unnest(ARRAY[1,2,3,6,8]) n;
INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal)
VALUES(pg_temp.v7(4,7),pg_temp.v7(1,1),pg_temp.v7(7,1),1,'\x00000064000000640000','\x01','map-1','r1','\x01',1);
INSERT INTO game_corpse_source_races(item_instance_id,mint_transaction_id,race_key,race_definition_revision)
VALUES(pg_temp.v7(4,7),pg_temp.v7(5,7),current_setting('oteryn.sample_plan')::jsonb->>'creature_target','r1');
INSERT INTO game_item_mint_receipts(death_world_id,death_channel_id,death_scope_ownership_generation,death_actor_local_id,death_actor_local_generation,loot_table_family,loot_table_production_key,loot_table_revision_ref,loot_purpose_key,draw_ordinal,intent_binding,transaction_id,event_id,item_instance_id,occurred_at,envelope_sha256,committed_at,materialized_at,death_scope_kind,death_scope_key)
SELECT pg_temp.v7(1,1),pg_temp.v7(7,1),1,1,1,'Item','x','r1','CORPSE_MATERIALIZATION',0,decode(repeat('01',33),'hex'),pg_temp.v7(5,7),pg_temp.v7(9,7),pg_temp.v7(4,7),now_ms,sha256('x'),now_ms,now_ms,
 1,game_item_death_scope_key(pg_temp.v7(1,1),1::smallint,pg_temp.v7(7,1),NULL)
FROM (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1000 AS now_ms) clock;

-- One sample of actor 1 through the runtime role. `used` is the recorded tool (NULL: none) and
-- `sampled` the tool of the corpse sample; `fault` breaks one fact.
CREATE FUNCTION pg_temp.sample(plan JSONB, used INT, sampled INT, fault TEXT DEFAULT '') RETURNS TEXT LANGUAGE plpgsql AS $$
DECLARE answer TEXT; actor UUID:=pg_temp.v7(2,1); cause UUID:=pg_temp.v7(8,1); k TEXT:=plan->>'key';
BEGIN
 BEGIN
  SET LOCAL session_replication_role=replica;
  INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at)
  VALUES(actor,'command',cause,1,k,plan->>'quest','\x01','r1',sha256('x'),false,ARRAY['oteryn:quest-progress/case'],ARRAY[0],ARRAY[1],1,2,1,1,0,0,'r1','r1','r1','r1','r1','r1','r1','r1',1);
  IF fault<>'earlier transaction' THEN SET LOCAL session_replication_role=origin; SET LOCAL ROLE oteryn_game_runtime; END IF;
  IF used IS NOT NULL THEN
   INSERT INTO game_quest_carried_presence(character_id,cause_id,cause_ordinal,transition_key,item_instance_id,before_item,before_location,location_kind,ingress,created_xact_id)
   SELECT actor,cause,CASE fault WHEN 'other command' THEN 2 ELSE 1 END,k,i.item_instance_id,
    to_jsonb(i)||CASE fault WHEN 'other state' THEN '{"quantity":2}'::jsonb ELSE '{}' END,
    COALESCE(c.location,'{}'),COALESCE(c.kind,'container'),CASE fault WHEN 'other intent' THEN '\x02'::bytea ELSE '\x01' END,
    CASE fault WHEN 'earlier transaction' THEN '3'::xid8 ELSE pg_current_xact_id() END
   FROM game_item_instances i LEFT JOIN game_quest_callback_carried(actor,pg_temp.v7(1,1)) c ON c.item=i.item_instance_id
   WHERE i.item_instance_id=pg_temp.v7(4,used);
  END IF;
  IF fault='earlier transaction' THEN SET LOCAL session_replication_role=origin; SET LOCAL ROLE oteryn_game_runtime; END IF;
  INSERT INTO game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key,plan,grant_keys)
  VALUES(actor,cause,1,k,plan,'{}');
  IF sampled IS NOT NULL THEN
   INSERT INTO game_quest_corpse_samples(character_id,cause_id,cause_ordinal,transition_key,world_id,channel_id,scope_generation,corpse_item,source_item,appearance,maximum_age_ms,actor_position,before_item,before_ground,ingress)
   SELECT actor,cause,1,k,i.world_id,g.channel_id,1,i.item_instance_id,pg_temp.v7(4,sampled),
    (plan #>> '{corpse_target,appearance}')::bigint,(plan #>> '{corpse_target,maximum_age_ms}')::int,'[101,100,0]',to_jsonb(i),to_jsonb(g),'\x01'
   FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) WHERE i.item_instance_id=pg_temp.v7(4,7);
   IF NOT FOUND THEN RAISE EXCEPTION 'the sample was not recorded'; END IF;
   SET CONSTRAINTS game_quest_carried_use_complete,game_quest_corpse_sample_complete,game_quest_reward_corpse_sample_complete IMMEDIATE;
  ELSE SET CONSTRAINTS game_quest_carried_use_complete IMMEDIATE; END IF;
  RAISE EXCEPTION USING ERRCODE='P0999',MESSAGE='accepted';
 EXCEPTION WHEN SQLSTATE 'P0999' OR check_violation THEN answer:=SQLERRM;
 END;
 RETURN answer;
END $$;
COMMIT;

DO $cases$
DECLARE plan JSONB:=current_setting('oteryn.sample_plan')::jsonb; cage JSONB:=current_setting('oteryn.cage_plan')::jsonb; k RECORD; answer TEXT;
 unproven CONSTANT TEXT:='non-consuming carried quest use lacks exact selected-instance proof';
 untied CONSTANT TEXT:='corpse sample lacks its retained tool';
 consumed CONSTANT TEXT:='carried quest tool lacks exact selected input';
BEGIN
 FOR k IN SELECT * FROM (VALUES
  ('the sample',plan,1,1,'','accepted'),
  ('the other carried tool',plan,2,2,'','accepted'),
  ('the cage, carried guard',cage,8,NULL::int,'','accepted'),
  ('the cage without a proof',cage,NULL,NULL,'',unproven),
  ('no proof',plan,NULL,1,'',unproven),
  ('proof of another command',plan,1,1,'other command',unproven),
  ('proof of an earlier transaction',plan,1,1,'earlier transaction',unproven),
  ('proof of another item state',plan,1,1,'other state',unproven),
  ('another item',plan,3,3,'',unproven),
  ('a tool nobody carries',plan,4,4,'',unproven),
  ('a tool of another actor',plan,6,6,'',unproven),
  ('a sample of another tool',plan,1,2,'',untied),
  ('another intent',plan,1,1,'other intent',untied),
  ('the tool not presented',plan||'{"present":[]}',1,1,'',unproven),
  -- A plan that takes its tool, or samples no corpse, still meets the consumed-tool rule.
  ('no corpse target',plan-'corpse_target',1,NULL,'',consumed),
  ('the tool taken',plan||jsonb_build_object('take',plan->'present'),1,1,'','carried quest tool lacks selected-instance proof')
 ) v(label,plan,used,sampled,fault,wanted) LOOP
  answer:=pg_temp.sample(k.plan,k.used,k.sampled,k.fault);
  IF answer IS DISTINCT FROM k.wanted THEN RAISE EXCEPTION 'corpse sample case %: % instead of %',k.label,answer,k.wanted; END IF;
  RAISE NOTICE 'corpse sample case %: %',k.label,answer;
 END LOOP;
END $cases$;
