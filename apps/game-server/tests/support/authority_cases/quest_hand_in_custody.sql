-- 5223: a hand-in reads custody by key. Every refusal of the former inventory walk stays.
-- Runs on a migrated database, in one transaction that is rolled back.
BEGIN;
CREATE FUNCTION pg_temp.v7(kind INT, n BIGINT) RETURNS UUID LANGUAGE sql IMMUTABLE AS
$$ SELECT (lpad(to_hex(kind),8,'0')||'-0000-7000-8000-'||lpad(to_hex(n),12,'0'))::uuid $$;
CREATE FUNCTION pg_temp.actor(c INT) RETURNS UUID LANGUAGE sql IMMUTABLE AS $$ SELECT pg_temp.v7(2,c) $$;
-- Item n of actor c. Fixture rows are written without triggers; the guards run later.
CREATE FUNCTION pg_temp.item(c INT, n INT) RETURNS UUID LANGUAGE sql IMMUTABLE AS $$ SELECT pg_temp.v7(4,c*1000+n) $$;
CREATE FUNCTION pg_temp.mint(c INT, n INT) RETURNS void LANGUAGE sql AS $$
 INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
 VALUES(pg_temp.item(c,n),pg_temp.v7(1,1),'Item','oteryn:item.tibia.i22516','definition-r1',100,1,pg_temp.v7(5,c*1000+n)) $$;
CREATE FUNCTION pg_temp.place(p_kind TEXT, c INT, p_item UUID, p_parent UUID, n INT) RETURNS void LANGUAGE plpgsql AS $$
DECLARE w UUID:=pg_temp.v7(1,1); tx UUID:=pg_temp.v7(6,c*1000+n);
BEGIN
 CASE p_kind
 WHEN 'backpack' THEN INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(pg_temp.actor(c),p_item,w,tx);
 WHEN 'container' THEN INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(p_item,w,pg_temp.actor(c),p_parent,n,tx);
 WHEN 'nested' THEN INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(p_item,w,p_parent,n,tx);
 WHEN 'equipment' THEN INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(pg_temp.actor(c),6,p_item,w,tx);
 END CASE;
END $$;
CREATE FUNCTION pg_temp.expect(label TEXT, actual ANYELEMENT, wanted ANYELEMENT) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
 IF actual IS DISTINCT FROM wanted THEN RAISE EXCEPTION 'hand-in custody case %: % instead of %',label,actual,wanted; END IF;
END $$;
SET LOCAL session_replication_role=replica;
DO $setup$
DECLARE c INT; n INT;
BEGIN
 -- 1, 2: backpack 0, bag 1 and stack 2 in it, stack 3 in the bag, 4 worn.
 FOR c IN 1..2 LOOP
  FOR n IN 0..4 LOOP PERFORM pg_temp.mint(c,n); END LOOP;
  PERFORM pg_temp.place('backpack',c,pg_temp.item(c,0),NULL,1);
  PERFORM pg_temp.place('container',c,pg_temp.item(c,1),pg_temp.item(c,0),1);
  PERFORM pg_temp.place('container',c,pg_temp.item(c,2),pg_temp.item(c,0),2);
  PERFORM pg_temp.place('nested',c,pg_temp.item(c,3),pg_temp.item(c,1),3);
  PERFORM pg_temp.place('equipment',c,pg_temp.item(c,4),NULL,4);
 END LOOP;
 -- 3: exactly 500 rows. 4: one more. Item 501 is worn, outside the tree limits.
 FOR c IN 3..4 LOOP
  FOR n IN 0..496+c LOOP PERFORM pg_temp.mint(c,n); END LOOP;
  PERFORM pg_temp.mint(c,501);
  PERFORM pg_temp.place('backpack',c,pg_temp.item(c,0),NULL,1);
  PERFORM pg_temp.place('container',c,pg_temp.item(c,g),pg_temp.item(c,0),g) FROM generate_series(1,20) g;
  PERFORM pg_temp.place('nested',c,pg_temp.item(c,g),pg_temp.item(c,1+g%20),g) FROM generate_series(21,496+c) g;
  PERFORM pg_temp.place('equipment',c,pg_temp.item(c,501),NULL,501);
 END LOOP;
 -- 5: a chain of depth 8. 6: a chain of depth 9.
 FOR c IN 5..6 LOOP
  FOR n IN 0..3+c LOOP PERFORM pg_temp.mint(c,n); END LOOP;
  PERFORM pg_temp.place('backpack',c,pg_temp.item(c,0),NULL,1);
  PERFORM pg_temp.place('container',c,pg_temp.item(c,1),pg_temp.item(c,0),1);
  PERFORM pg_temp.place('nested',c,pg_temp.item(c,g),pg_temp.item(c,g-1),g) FROM generate_series(2,3+c) g;
 END LOOP;
 -- 7: an entry in the backpack that names another character.
 -- 9: entries in another world than their backpack.
 -- 8: a stack in the backpack that also has a place in the bag of actor 2.
 FOR c IN 7..9 LOOP
  FOR n IN 0..2 LOOP PERFORM pg_temp.mint(c,n); END LOOP;
  PERFORM pg_temp.place('backpack',c,pg_temp.item(c,0),NULL,1);
 END LOOP;
 PERFORM pg_temp.place('container',2,pg_temp.item(7,1),pg_temp.item(7,0),71);
 PERFORM pg_temp.place('container',8,pg_temp.item(8,1),pg_temp.item(8,0),1);
 PERFORM pg_temp.place('nested',2,pg_temp.item(8,1),pg_temp.item(2,1),81);
 PERFORM pg_temp.place('container',9,pg_temp.item(9,1),pg_temp.item(9,0),1);
 PERFORM pg_temp.place('nested',9,pg_temp.item(9,2),pg_temp.item(9,0),2);
 UPDATE game_item_nested_entries SET world_id=pg_temp.v7(1,2) WHERE item_instance_id=pg_temp.item(9,2);
 UPDATE game_item_container_entries SET world_id=pg_temp.v7(1,2) WHERE item_instance_id=pg_temp.item(9,1);
 -- 10: bag 1 has two places in the backpack and holds 300 stacks. The walk meets them twice.
 FOR n IN 0..301 LOOP PERFORM pg_temp.mint(10,n); END LOOP;
 PERFORM pg_temp.place('backpack',10,pg_temp.item(10,0),NULL,1);
 PERFORM pg_temp.place('container',10,pg_temp.item(10,1),pg_temp.item(10,0),1);
 PERFORM pg_temp.place('nested',10,pg_temp.item(10,1),pg_temp.item(10,0),1);
 PERFORM pg_temp.place('nested',10,pg_temp.item(10,g),pg_temp.item(10,1),g) FROM generate_series(2,301) g;
END $setup$;
SET LOCAL session_replication_role=origin;

-- Admission: the same answer as the walk for every item, kind and location of every actor,
-- in its own world and in another one.
DO $admission$
DECLARE compared INT; different INT; accepted INT;
BEGIN
 CREATE TEMP TABLE placed ON COMMIT DROP AS
  SELECT item_instance_id item,'backpack' kind,to_jsonb(l) location FROM game_item_container_slots l
  UNION ALL SELECT item_instance_id,'container',to_jsonb(l) FROM game_item_container_entries l
  UNION ALL SELECT item_instance_id,'nested',to_jsonb(l) FROM game_item_nested_entries l
  UNION ALL SELECT item_instance_id,'equipment',to_jsonb(l) FROM game_character_equipment_slots l;
 CREATE TEMP TABLE walked ON COMMIT DROP AS
  SELECT c,w,g.* FROM generate_series(1,10) c, generate_series(1,2) w,
   LATERAL game_quest_callback_carried(pg_temp.actor(c),pg_temp.v7(1,w)) g;
 -- The wrong location is the item's own row with another placement.
 SELECT count(*),count(*) FILTER(WHERE old<>new),count(*) FILTER(WHERE new) INTO compared,different,accepted FROM (
  SELECT EXISTS(SELECT 1 FROM walked q WHERE q.c=a.c AND q.w=a.w AND q.item=p.item AND q.kind=k.kind AND q.location=l.location) old,
         game_quest_callback_carried_at(pg_temp.actor(a.c),pg_temp.v7(1,a.w),p.item,k.kind,l.location) new
  FROM (SELECT * FROM placed WHERE item IN(SELECT pg_temp.item(c,n) FROM generate_series(1,10) c, unnest(ARRAY[0,1,2,3,4,7,8,9,21,498,499,500,501]) n)) p
  CROSS JOIN (SELECT c,w FROM generate_series(1,10) c,generate_series(1,2) w) a
  CROSS JOIN (VALUES('backpack'),('container'),('nested'),('equipment'),('ground')) k(kind)
  CROSS JOIN LATERAL (VALUES(p.location),(p.location||jsonb_build_object('placed_transaction_id',pg_temp.v7(6,0)))) l(location)
 ) z;
 PERFORM pg_temp.expect('admission differs from the walk',different,0);
 IF accepted<30 OR compared<2000 THEN RAISE EXCEPTION 'admission comparison is too small: % of %',accepted,compared; END IF;
 -- The limits themselves, so that the comparison cannot pass on two silent answers.
 PERFORM pg_temp.expect('limit '||want.label,
   game_quest_callback_carried_at(pg_temp.actor(want.c),pg_temp.v7(1,1),p.item,p.kind,p.location),want.ok)
 FROM (VALUES('500 rows',3,499,true),('501 rows',4,499,false),('501 rows, worn',4,501,true),
   ('depth 8',5,8,true),('depth 9, deepest',6,9,false),('depth 9, first',6,1,false),
   ('entry of another character',7,1,false),('under an item with two places',10,2,false),
   ('entry of another world',9,1,false)) want(label,c,n,ok)
 JOIN placed p ON p.item=pg_temp.item(want.c,want.n);
 PERFORM pg_temp.expect('no location',game_quest_callback_carried_at(pg_temp.actor(1),pg_temp.v7(1,1),pg_temp.item(1,2),'container',NULL),false);
 RAISE NOTICE 'QUEST_HAND_IN_ADMISSION % compared % accepted',compared,accepted;
END $admission$;

-- Completion: consume `used` pieces of actor 1's item through the real guards as the runtime
-- role, leave the item in `stays` and ask only the quest check. The general one-location
-- guard also refuses a retired item with a place, so it must not answer first.
CREATE FUNCTION pg_temp.hand_in(n INT, used INT, stays TEXT) RETURNS TEXT LANGUAGE plpgsql AS $$
DECLARE i game_item_instances%ROWTYPE; p RECORD; answer TEXT:='accepted';
 tx UUID:=pg_temp.v7(7,1); cause UUID:=pg_temp.v7(8,1); actor UUID:=pg_temp.actor(1);
 k TEXT:='oteryn:quest-reward/custody-case';
BEGIN
 SELECT * INTO STRICT i FROM game_item_instances WHERE item_instance_id=pg_temp.item(1,n);
 SELECT * INTO STRICT p FROM placed WHERE item=i.item_instance_id;
 IF stays='wrong location' THEN p.location:=p.location||jsonb_build_object('placed_transaction_id',pg_temp.v7(6,0)); stays:='nowhere'; END IF;
 IF stays='wrong actor' THEN actor:=pg_temp.actor(2); stays:='nowhere'; END IF;
 BEGIN
  SET LOCAL session_replication_role=replica;
  INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at)
  VALUES(actor,'command',cause,1,k,'oteryn:quest.royal_costume_outfits_quest','\x01','r1',sha256('x'),false,ARRAY['oteryn:t'],ARRAY[0],ARRAY[1],5,6,1,1,0,0,'r1','r1','r1','r1','r1','r1','r1','r1',1);
  INSERT INTO game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key,plan,grant_keys)
  VALUES(actor,cause,1,k,'{}','{}');
  -- Contents are refused at admission, so an input container is empty.
  DELETE FROM game_item_nested_entries WHERE parent_item_instance_id=i.item_instance_id;
  DELETE FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id;
  SET LOCAL session_replication_role=origin;
  SET LOCAL ROLE oteryn_game_runtime;
  INSERT INTO game_quest_callback_consumptions(transaction_id,item_instance_id,character_id,cause_id,cause_ordinal,transition_key,before_item,quantity,proof,proof_sha256,before_location,location_kind)
  VALUES(tx,i.item_instance_id,actor,cause,1,k,to_jsonb(i),used,'\x7b7d',sha256('\x7b7d'),p.location,p.kind);
  UPDATE game_item_instances SET quantity=quantity-used,lifecycle=CASE WHEN quantity=used THEN 2 ELSE 1 END,last_transaction_id=tx
   WHERE item_instance_id=i.item_instance_id;
  RESET ROLE;
  IF stays<>'here' THEN
   SET LOCAL session_replication_role=replica;
   DELETE FROM game_item_container_slots WHERE item_instance_id=i.item_instance_id;
   DELETE FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id;
   DELETE FROM game_item_nested_entries WHERE item_instance_id=i.item_instance_id;
   DELETE FROM game_character_equipment_slots WHERE item_instance_id=i.item_instance_id;
   IF stays<>'nowhere' THEN
    -- Free the other actor's own place, then put the item there.
    IF stays='backpack' THEN DELETE FROM game_item_container_slots WHERE character_id=pg_temp.actor(2); END IF;
    IF stays='equipment' THEN DELETE FROM game_character_equipment_slots WHERE character_id=pg_temp.actor(2); END IF;
    PERFORM pg_temp.place(stays,2,i.item_instance_id,pg_temp.item(2,CASE stays WHEN 'nested' THEN 1 ELSE 0 END),90);
   END IF;
   SET LOCAL session_replication_role=origin;
  END IF;
  SET LOCAL ROLE oteryn_game_runtime;
  SET CONSTRAINTS game_quest_callback_complete IMMEDIATE;
  RAISE EXCEPTION USING ERRCODE='P0999',MESSAGE='accepted';
 EXCEPTION WHEN SQLSTATE 'P0999' OR check_violation THEN answer:=SQLERRM;
 END;
 RETURN answer;
END $$;
DO $completion$
DECLARE refused CONSTANT TEXT:='incomplete atomic carried quest input';
 unowned CONSTANT TEXT:='quest carried input lacks plain owned custody'; k RECORD; other TEXT;
BEGIN
 FOR k IN SELECT * FROM (VALUES(0,'backpack'),(2,'container'),(3,'nested'),(4,'equipment')) v(n,kind) LOOP
  PERFORM pg_temp.expect(k.kind||' consumed',pg_temp.hand_in(k.n,100,'nowhere'),'accepted');
  PERFORM pg_temp.expect(k.kind||' consumed, still in place',pg_temp.hand_in(k.n,100,'here'),refused);
  PERFORM pg_temp.expect(k.kind||' partly consumed',pg_temp.hand_in(k.n,40,'here'),'accepted');
  PERFORM pg_temp.expect(k.kind||' partly consumed, place lost',pg_temp.hand_in(k.n,40,'nowhere'),refused);
  PERFORM pg_temp.expect(k.kind||' admitted at another location',pg_temp.hand_in(k.n,100,'wrong location'),unowned);
  PERFORM pg_temp.expect(k.kind||' admitted for another character',pg_temp.hand_in(k.n,100,'wrong actor'),unowned);
  -- The walk looked only at the acting character; the lookups see every owner.
  FOREACH other IN ARRAY ARRAY['backpack','container','nested','equipment'] LOOP
   PERFORM pg_temp.expect(k.kind||' consumed, now in another '||other,pg_temp.hand_in(k.n,100,other),refused);
  END LOOP;
 END LOOP;
 RAISE NOTICE 'QUEST_HAND_IN_COMPLETION PASS';
END $completion$;
ROLLBACK;
