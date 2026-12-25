-- 5235: the Noodles escort keeps the selected collar and proves it with its own action.
-- Runs on a migrated database. The caller sets oteryn.escort_plan to the durable plan.
-- The fixture is committed first, so a case can tell an item it writes from one it finds.
BEGIN;
CREATE FUNCTION pg_temp.v7(kind INT, n BIGINT) RETURNS UUID LANGUAGE sql IMMUTABLE AS
$$ SELECT (lpad(to_hex(kind),8,'0')||'-0000-7000-8000-'||lpad(to_hex(n),12,'0'))::uuid $$;
CREATE FUNCTION pg_temp.source(item UUID) RETURNS JSONB LANGUAGE sql IMMUTABLE AS
$$ SELECT jsonb_agg(get_byte(uuid_send(item),n) ORDER BY n) FROM generate_series(0,15) bytes(n) $$;
SET LOCAL session_replication_role=replica;
INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
SELECT pg_temp.v7(1,1),7,d,'map-1',d,d,d,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01' FROM (SELECT sha256('x') d) x;
INSERT INTO game_world_change_days(world_id,reset_epoch,decision) VALUES(pg_temp.v7(1,1),7,'{}');
INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
SELECT pg_temp.v7(2,n),pg_temp.v7(3,n),pg_temp.v7(1,1),1,1,'r1','r1','r1','r1','Escort '||chr(64+n) FROM generate_series(1,2) n;
-- 0: backpack. 1: the collar. 2: a second collar. 3: another tool. 4: a collar nobody carries.
-- 5: a backpack and 6: a collar of the other actor. 7: a retired collar still in its place.
INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id,last_transaction_id)
SELECT pg_temp.v7(4,n),pg_temp.v7(1,1),'Item','oteryn:item.tibia.i'||(ARRAY[2854,14156,14156,3456,14156,2854,14156,14156])[n+1],'definition-r1',CASE n WHEN 7 THEN 0 ELSE 1 END,CASE n WHEN 7 THEN 2 ELSE 1 END,pg_temp.v7(5,n),pg_temp.v7(5,n)
FROM generate_series(0,7) n;
INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
VALUES(pg_temp.v7(2,1),pg_temp.v7(4,0),pg_temp.v7(1,1),pg_temp.v7(6,0)),(pg_temp.v7(2,2),pg_temp.v7(4,5),pg_temp.v7(1,1),pg_temp.v7(6,5));
INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
SELECT pg_temp.v7(4,n),pg_temp.v7(1,1),pg_temp.v7(2,CASE n WHEN 6 THEN 2 ELSE 1 END),pg_temp.v7(4,CASE n WHEN 6 THEN 5 ELSE 0 END),n,pg_temp.v7(6,n)
FROM unnest(ARRAY[1,2,3,6,7]) n;

-- One escort of actor 1 through the runtime role. `used` is the instance on the escort action
-- (NULL: no action), `fault` breaks one fact. The answer is the guard's own message.
CREATE FUNCTION pg_temp.escort(plan JSONB, used INT, fault TEXT DEFAULT '') RETURNS TEXT LANGUAGE plpgsql AS $$
DECLARE answer TEXT; actor UUID:=pg_temp.v7(2,1); cause UUID:=pg_temp.v7(8,1); item UUID:=pg_temp.v7(4,used);
 k TEXT:=plan->>'key';
 proof JSONB:=jsonb_build_object('carried_use',jsonb_build_object('source',pg_temp.source(item),'intent','[8,1]'::jsonb));
BEGIN
 IF fault='other source' THEN proof:=jsonb_set(proof,'{carried_use,source}',pg_temp.source(pg_temp.v7(4,2))); END IF;
 IF fault='empty intent' THEN proof:=jsonb_set(proof,'{carried_use,intent}','[]'); END IF;
 IF fault='malformed intent' THEN proof:=jsonb_set(proof,'{carried_use,intent}','[256]'); END IF;
 IF fault='no use' THEN proof:='{}'; END IF;
 BEGIN
  SET LOCAL session_replication_role=replica;
  INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at)
  VALUES(actor,'command',cause,1,k,plan->>'quest','\x01','r1',sha256('x'),false,
   ARRAY['oteryn:quest-progress/world-change-journal/noodles_is_gone/escorts','oteryn:quest-progress/world-change-journal/noodles_is_gone/phase'],
   ARRAY[0,1],ARRAY[1,2],1,2,1,1,0,0,'r1','r1','r1','r1','r1','r1','r1','r1',1);
  IF fault='earlier transaction' THEN
   INSERT INTO game_world_change_escort_actions(world_id,reset_epoch,change_key,returned,character_id,cause_id,cause_ordinal,transition_key,item_instance_id,proof,created_xact_id)
   VALUES(pg_temp.v7(1,1),7,'noodles_is_gone',false,actor,cause,1,k,item,convert_to(proof::text,'UTF8'),'3');
  END IF;
  SET LOCAL session_replication_role=origin;
  SET LOCAL ROLE oteryn_game_runtime;
  IF used IS NOT NULL AND fault<>'earlier transaction' THEN
   INSERT INTO game_world_change_escort_actions(world_id,reset_epoch,change_key,returned,character_id,cause_id,cause_ordinal,transition_key,item_instance_id,proof)
   VALUES(pg_temp.v7(1,1),7,'noodles_is_gone',fault='return',actor,cause,
    CASE fault WHEN 'other command' THEN 2 ELSE 1 END,
    CASE fault WHEN 'other key' THEN 'oteryn:quest-reward/custody-case' ELSE k END,
    CASE WHEN fault<>'return' THEN item END,CASE WHEN fault<>'return' THEN convert_to(proof::text,'UTF8') END);
  END IF;
  INSERT INTO game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key,plan,grant_keys)
  VALUES(actor,cause,1,k,plan,'{}');
  IF fault='every guard' THEN SET CONSTRAINTS ALL IMMEDIATE;
  ELSE SET CONSTRAINTS game_quest_carried_use_complete IMMEDIATE; END IF;
  RAISE EXCEPTION USING ERRCODE='P0999',MESSAGE='accepted';
 EXCEPTION WHEN SQLSTATE 'P0999' OR check_violation THEN answer:=SQLERRM;
 END;
 RETURN answer;
END $$;
CREATE FUNCTION pg_temp.expect(label TEXT, actual TEXT, wanted TEXT) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
 IF actual IS DISTINCT FROM wanted THEN RAISE EXCEPTION 'escort collar case %: % instead of %',label,actual,wanted; END IF;
 RAISE NOTICE 'escort collar case %: %',label,actual;
END $$;
COMMIT;

DO $cases$
DECLARE plan JSONB:=current_setting('oteryn.escort_plan')::jsonb; k RECORD;
 unproven CONSTANT TEXT:='world escort lacks its retained collar';
 foreign_use CONSTANT TEXT:='world escort ingress differs from its collar';
 consumed CONSTANT TEXT:='carried quest tool lacks exact selected input';
 -- The other tool of the bag, named by plan and action alike.
 swapped JSONB:=plan||'{"carried_item":"oteryn:item.tibia.i3456","present":[{"item":"oteryn:item.tibia.i3456","count":1}]}';
BEGIN
 PERFORM pg_temp.expect('the escort',pg_temp.escort(plan,1),'accepted');
 PERFORM pg_temp.expect('the escort, every deferred guard',pg_temp.escort(plan,1,'every guard'),'accepted');
 PERFORM pg_temp.expect('the other carried collar',pg_temp.escort(plan,2),'accepted');
 FOR k IN SELECT * FROM (VALUES
   ('no escort action',plan,NULL,'',unproven),
   ('action of another command',plan,1,'other command',unproven),
   ('action of another transition',plan,1,'other key',unproven),
   ('action of an earlier transaction',plan,1,'earlier transaction',unproven),
   ('return action',plan,1,'return',unproven),
   ('action on another item',plan,3,'',unproven),
   ('plan and action on another item',swapped,3,'',unproven),
   ('collar nobody carries',plan,4,'',unproven),
   ('collar of another actor',plan,6,'',unproven),
   ('retired collar',plan,7,'',unproven),
   ('use of another collar',plan,1,'other source',foreign_use),
   ('empty intent',plan,1,'empty intent',foreign_use),
   ('malformed intent',plan,1,'malformed intent',foreign_use),
   ('no use in the proof',plan,1,'no use',foreign_use),
   ('collar taken',plan||'{"take":[{"item":"oteryn:item.tibia.i14156","count":1}]}',1,'',unproven),
   ('item given',plan||'{"give":{"item":"oteryn:item.tibia.i3035","count":5,"contents":[]}}',1,'',unproven),
   ('collar not presented',plan-'present',1,'',unproven),
   ('another target',plan||'{"creature_target":"oteryn:npc.king_tibianus"}',1,'',unproven),
   -- The same plan and action under any other transition still meet the consumed-tool rule.
   ('another transition',plan||'{"key":"oteryn:quest-reward/custody-case"}',1,'',consumed),
   ('another transition without an action',plan||'{"key":"oteryn:quest-reward/custody-case"}',NULL,'',consumed)
 ) v(label,plan,used,fault,wanted) LOOP
  PERFORM pg_temp.expect(k.label,pg_temp.escort(k.plan,k.used,k.fault),k.wanted);
 END LOOP;
END $cases$;

-- A collar written by the same transaction is not the retained one. The write is rolled back.
BEGIN;
SET LOCAL session_replication_role=replica;
UPDATE game_item_instances SET state_revision=state_revision+1 WHERE item_instance_id=pg_temp.v7(4,1);
SELECT pg_temp.expect('changed collar',pg_temp.escort(current_setting('oteryn.escort_plan')::jsonb,1),'world escort lacks its retained collar');
SELECT pg_temp.expect('unchanged collar beside it',pg_temp.escort(current_setting('oteryn.escort_plan')::jsonb,2),'accepted');
ROLLBACK;
-- The locks the runtime takes on the collar are not a change.
BEGIN;
SELECT 1 FROM game_item_instances WHERE item_instance_id=pg_temp.v7(4,1) FOR UPDATE;
SELECT pg_temp.expect('locked collar',pg_temp.escort(current_setting('oteryn.escort_plan')::jsonb,1),'accepted');
ROLLBACK;
