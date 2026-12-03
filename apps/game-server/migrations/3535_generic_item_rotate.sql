-- Rotation-only projection of native-gameplay/house-decoration-actions.json,
-- item-transform-profiles.json and questpc4-treasure-reward-profiles.json.
-- The durable owner resolves the exact production definition and revision
-- from the admitted Content generation.
CREATE FUNCTION game_generic_rotate_pair(p_before text,p_after text) RETURNS boolean
LANGUAGE sql IMMUTABLE STRICT AS $$
 SELECT EXISTS(SELECT 1 FROM (VALUES
  (2025,2059),(2029,2045),(2030,2048),(2043,2044),(2044,2029),(2045,2043),(2046,2047),(2047,2030),
  (2048,2046),(2059,2060),(2060,2061),(2061,2025),(2346,2347),(2347,2346),(2348,2349),(2349,2348),
  (2350,2351),(2351,2350),(2358,2359),(2359,2360),(2360,2361),(2361,2358),(2366,2369),(2367,2368),
  (2368,2366),(2369,2367),(2374,2377),(2375,2376),(2376,2374),(2377,2375),(2378,2381),(2379,2380),
  (2380,2378),(2381,2379),(2382,2385),(2383,2384),(2384,2382),(2385,2383),(2418,2421),(2419,2420),
  (2420,2418),(2421,2419),(2422,2425),(2423,2424),(2424,2422),(2425,2423),(2431,2434),(2432,2431),
  (2433,2432),(2434,2433),(2441,2444),(2442,2441),(2443,2442),(2444,2443),(2445,2448),(2446,2445),
  (2447,2446),(2448,2447),(2449,2452),(2450,2451),(2451,2449),(2452,2450),(2465,2468),(2466,2465),
  (2467,2466),(2468,2467),(2483,2486),(2484,2485),(2485,2483),(2486,2484),(2959,2962),(2960,2961),
  (2961,2959),(2962,2960),(2963,2964),(2964,2963),(2997,2998),(2998,2999),(2999,3000),(3000,2997),
  (3484,3487),(3485,3486),(3486,3484),(3487,3485),(6109,6110),(6110,6109),(6111,6112),(6112,6111),
  (6355,6357),(6356,6358),(6357,6359),(6358,6360),(6359,6361),(6360,6362),(6361,6355),(6362,6356),
  (6367,6370),(6368,6367),(6369,6368),(6370,6369),(7860,7862),(7862,7860),(9616,9617),(9617,9618),
  (9618,9619),(9619,9616),(10210,10211),(10211,10210),(10212,10214),(10213,10212),(10214,10215),(10215,10213),
  (10286,10287),(10287,10286),(14754,14755),(14755,14754),(18015,18016),(18016,18015),(18017,18018),(18018,18017),
  (18019,18020),(18020,18019),(23399,23400),(23400,23399),(23401,23402),(23402,23401),(23403,23404),(23404,23405),
  (23405,23406),(23406,23403),(23407,23408),(23408,23409),(23409,23410),(23410,23407),(23411,23414),(23414,23411),
  (23417,23418),(23418,23417),(23419,23420),(23420,23419),(23421,23422),(23422,23421),(23423,23424),(23424,23425),
  (23425,23426),(23426,23423),(23427,23428),(23428,23429),(23429,23430),(23430,23427),(23434,23435),(23435,23434),
  (23436,23437),(23437,23436),(23438,23439),(23439,23438),(23440,23441),(23441,23440),(23693,23694),(23694,23695),
  (23695,23696),(23696,23693),(23698,23699),(23699,23698),(23700,23701),(23701,23700),(23702,23704),(23704,23705),
  (23705,23706),(23706,23702),(25103,25104),(25104,25103),(25174,25175),(25175,25174),(25182,25183),(25183,25182),
  (25221,25222),(25222,25223),(25223,25224),(25224,25221),(25225,25226),(25226,25225),(25227,25228),(25228,25227),
  (25229,25230),(25230,25231),(25231,25232),(25232,25229),(25720,25721),(25721,25720),(25722,25723),(25723,25722),
  (26081,26082),(26082,26081),(26083,26084),(26084,26083),(26101,26102),(26102,26103),(26103,26104),(26104,26101),
  (26105,26106),(26106,26105),(26107,26108),(26108,26107),(26109,26110),(26110,26109),(26112,26113),(26113,26112),
  (26156,26157),(26157,26158),(26158,26159),(26159,26156),(26160,26161),(26161,26160),(26162,26163),(26163,26162),
  (26164,26165),(26165,26167),(26166,26164),(26167,26166),(26173,26174),(26174,26173),(27661,27662),(27662,27661),
  (27663,27664),(27664,27663),(27665,27666),(27666,27665),(27679,27680),(27680,27679),(27681,27682),(27682,27681),
  (27691,27693),(27692,27694),(27693,27691),(27694,27692),(27695,27696),(27696,27695),(27702,27703),(27703,27702),
  (28559,28560),(28560,28559),(28561,28562),(28562,28561),(28563,28564),(28564,28563),(28676,28677),(28677,28679),
  (28678,28676),(28679,28678),(28680,28681),(28681,28680),(28682,28683),(28683,28684),(28684,28685),(28685,28682),
  (28686,28687),(28687,28686),(28688,28689),(28689,28688),(28928,28929),(28929,28928),(28930,28931),(28931,28930),
  (28932,28933),(28933,28934),(28934,28935),(28935,28932),(28936,28937),(28937,28936),(28938,28940),(28939,28938),
  (28940,28941),(28941,28939),(28942,28943),(28943,28942),(28945,28946),(28946,28945),(30227,30228),(30228,30227),
  (30233,30235),(30234,30236),(30235,30233),(30236,30234),(30239,30240),(30240,30241),(30241,30242),(30242,30239),
  (30243,30244),(30244,30243),(30245,30246),(30246,30245),(31183,31184),(31184,31185),(31185,31186),(31186,31183),
  (31187,31189),(31188,31187),(31189,31190),(31190,31188),(31192,31193),(31193,31192),(31194,31195),(31195,31194),
  (31209,31223),(31210,31224),(31211,31225),(31212,31226),(31213,31214),(31214,31215),(31215,31216),(31216,31213),
  (31223,31209),(31224,31210),(31225,31211),(31226,31212),(31500,31502),(31502,31503),(31503,31504),(31504,31500),
  (31505,31506),(31506,31507),(31507,31508),(31508,31505),(31509,31510),(31510,31511),(31511,31512),(31512,31509),
  (31513,31514),(31514,31515),(31515,31516),(31516,31513),(31687,31689),(31688,31687),(31689,31690),(31690,31688),
  (31691,31692),(31692,31693),(31693,31694),(31694,31691),(31705,31706),(31706,31705),(31931,31932),(31932,31933),
  (31933,31934),(31934,31931),(31935,31936),(31936,31935),(31937,31938),(31938,31937),(31939,31940),(31940,31939),
  (31941,31942),(31942,31941),(31943,31944),(31944,31943),(31949,31950),(31950,31949),(31955,31956),(31956,31955),
  (32123,32128),(32128,32129),(32129,32130),(32130,32123),(32131,32132),(32132,32133),(32133,32134),(32134,32131),
  (32135,32136),(32136,32137),(32137,32138),(32138,32135),(32142,32143),(32143,32142),(32144,32145),(32145,32144),
  (32146,32147),(32147,32146),(32148,32149),(32149,32150),(32150,32151),(32151,32148),(32152,32153),(32153,32152),
  (32154,32155),(32155,32154),(32156,32157),(32157,32156),(32158,32159),(32159,32158),(32160,32163),(32161,32162),
  (32162,32161),(32163,32160),(32775,32776),(32776,32775),(32778,32779),(32779,32778),(32780,32781),(32781,32783),
  (32782,32780),(32783,32782),(32786,32787),(32787,32786),(32946,32947),(32947,32948),(32948,32949),(32949,32946),
  (32950,32951),(32951,32952),(32952,32953),(32953,32950),(32954,32955),(32955,32956),(32956,32957),(32957,32954),
  (32958,32959),(32959,32960),(32960,32961),(32961,32958),(32962,32963),(32963,32964),(32964,32965),(32965,32962),
  (32966,32967),(32967,32968),(32968,32969),(32969,32966),(32970,32971),(32971,32972),(32972,32973),(32973,32970),
  (33032,33033),(33033,33034),(33034,33035),(33035,33034),(33036,33037),(33037,33038),(33038,33039),(33039,33040),
  (33043,33045),(33044,33043),(33045,33046),(33046,33044),(34030,34032),(34031,34033),(34032,34030),(34033,34031),
  (34036,34037),(34037,34038),(34038,34039),(34039,34036),(34040,34042),(34041,34040),(34042,34043),(34043,34041),
  (34044,34046),(34045,34047),(34046,34044),(34047,34045),(34050,34051),(34051,34052),(34052,34053),(34053,34050),
  (34054,34056),(34055,34054),(34056,34057),(34057,34055),(34059,34058),(34060,34061),(34061,34060),(34062,34063),
  (34063,34062),(34064,34068),(34065,34069),(34066,34070),(34067,34071),(34068,34064),(34069,34065),(34070,34066),
  (34071,34067),(34272,34274),(34273,34275),(34274,34272),(34275,34273),(34278,34276),(34284,34287),(34285,34288),
  (34286,34289),(34287,34284),(34288,34285),(34289,34286),(34290,34291),(34291,34290),(34292,34293),(34293,34294),
  (34294,34295),(34295,34292),(34296,34297),(34297,34298),(34298,34299),(34299,34296),(34300,35156),(34301,35156),
  (34302,34303),(34303,34302),(34324,34325),(34325,34324),(35155,35156),(35156,35155),(35157,35158),(35158,35157),
  (35159,35160),(35160,35159),(35161,35183),(35162,35183),(35163,35164),(35164,35163),(35165,35166),(35166,35165),
  (35167,35168),(35168,35169),(35169,35170),(35170,35167),(35171,35172),(35172,35173),(35173,35174),(35174,35171),
  (35175,35176),(35176,35175),(35177,35178),(35178,35177),(35179,35180),(35180,35179),(35181,3182),(35182,35181),
  (35183,35184),(35184,35183),(35911,35912),(35912,35911),(35913,35914),(35914,35913),(35915,35916),(35916,35917),
  (35917,35918),(35918,35915),(35919,35920),(35920,35921),(35921,35922),(35922,35919),(35923,35924),(35924,35925),
  (35925,35926),(35926,35923),(35927,35956),(35949,35969),(35951,35971),(35954,35957),(35955,35958),(35956,35961),
  (35957,35960),(35958,35959),(35959,35962),(35960,35963),(35961,35964),(35962,35955),(35963,35954),(35964,35927),
  (35969,35949),(35971,35951),(36626,36627),(36627,36626),(36628,36629),(36629,36628),(36630,36631),(36631,36632),
  (36632,36633),(36633,36630),(36634,36635),(36635,36636),(36636,36637),(36637,36634),(36640,36641),(36641,36640),
  (36642,36643),(36643,36642),(36644,36645),(36645,36644),(37004,37005),(37005,37006),(37006,37007),(37007,37004),
  (37009,37010),(37010,37009),(37011,37012),(37012,37013),(37013,37014),(37014,37011),(37174,37175),(37175,37176),
  (37176,37177),(37177,37174),(37179,37180),(37180,37179),(37181,37182),(37182,37183),(37183,37184),(37184,37181),
  (37189,37190),(37190,37189),(37191,37192),(37192,37191),(37205,37208),(37206,37209),(37207,37210),(37208,37205),
  (37209,37206),(37210,37207),(37778,37779),(37779,37780),(37780,37781),(37781,37778),(37783,37782),(37784,37785),
  (37785,37784),(37801,37802),(37802,37801),(37804,37805),(37805,37804),(37815,37816),(37816,37815),(39419,39420),
  (39420,39421),(39421,39422),(39422,39419),(39423,39424),(39424,39423),(39425,39426),(39426,39425),(39441,39442),
  (39442,39441),(39504,39505),(39505,39506),(39506,39507),(39507,39504),(39517,39526),(39518,39525),(39519,39524),
  (39520,39523),(39521,39522),(39522,39521),(39523,39520),(39524,39519),(39525,39518),(39526,39517),(39768,39769),
  (39769,39770),(39770,39771),(39771,39768),(39775,39776),(39776,39775),(39777,39778),(39778,39779),(39779,39780),
  (39780,39777),(42267,42268),(42268,42269),(42269,42270),(42270,42267),(42271,42272),(42272,42271),(42273,42274),
  (42274,42273),(42275,42276),(42276,42277),(42277,42278),(42278,42275),(42320,42321),(42321,42322),(42322,42323),
  (42323,42320),(42324,42325),(42325,42324),(42326,42327),(42327,42326),(42328,42329),(42329,42330),(42330,42331),
  (42331,42328),(42332,42333),(42333,42332),(42334,42335),(42335,42334),(42346,42348),(42347,42349),(42348,42346),
  (42349,42347),(48574,48575),(48575,48574),(48576,48577),(48577,48576),(50435,50436),(50436,50435),(51186,51188),
  (51188,51189),(51189,51190),(51190,51186),(51196,51197),(51197,51198),(51198,51199),(51199,51196),(51204,51205),
  (51205,51204),(51206,51207),(51207,51206)
 ) AS p(source_id,target_id)
 WHERE p_before='oteryn:item.tibia.i'||p.source_id
   AND p_after='oteryn:item.tibia.i'||p.target_id)
$$;

CREATE TABLE game_generic_item_rotate_receipts (
 transaction_id uuid PRIMARY KEY CHECK(game_character_is_uuid_v7(transaction_id)),
 game_session_id uuid NOT NULL,
 command_id numeric(20,0) NOT NULL CHECK(command_id BETWEEN 1 AND 18446744073709551615),
 connection_generation numeric(20,0) NOT NULL CHECK(connection_generation>0),
 character_id uuid NOT NULL,
 item_instance_id uuid NOT NULL,
 intent bytea NOT NULL CHECK(octet_length(intent) BETWEEN 1 AND 55),
 before_item jsonb NOT NULL,
 after_key text NOT NULL,
 after_revision text NOT NULL,
 created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
 UNIQUE(game_session_id,command_id)
);
CREATE TRIGGER game_generic_item_rotate_receipts_immutable
 BEFORE UPDATE OR DELETE OR TRUNCATE ON game_generic_item_rotate_receipts
 FOR EACH STATEMENT EXECUTE FUNCTION game_item_immutable();

-- A root is either owned carried custody or ordinary Channel Ground. Stop the
-- walk at the existing eight-edge container bound and reject ownership
-- bindings on any node. The only allowed Ground locations are in this frame.
CREATE FUNCTION game_generic_rotate_path(p_item uuid,p_world uuid)
RETURNS TABLE(item uuid,depth integer) LANGUAGE sql STABLE AS $$
 WITH RECURSIVE path(item,depth) AS (
  SELECT p_item,0
  UNION ALL
  SELECT edge.parent,path.depth+1 FROM path JOIN LATERAL (
   SELECT n.parent_item_instance_id AS parent FROM game_item_nested_entries n
    WHERE n.item_instance_id=path.item AND n.world_id=p_world
   UNION ALL
   SELECT e.parent_item_instance_id FROM game_item_container_entries e
    WHERE e.item_instance_id=path.item AND e.world_id=p_world
   UNION ALL
   SELECT e.parent_item_instance_id FROM game_item_corpse_container_entries e
    WHERE e.item_instance_id=path.item AND e.world_id=p_world
  ) edge ON path.depth<8
 )
 SELECT path.item,path.depth FROM path
$$;

CREATE FUNCTION game_generic_rotate_location(
 p_item uuid,p_world uuid,p_channel uuid,p_character uuid,p_map text)
RETURNS TABLE(custody text,cell bytea) LANGUAGE sql STABLE SECURITY DEFINER AS $$
 WITH path AS MATERIALIZED (SELECT * FROM game_generic_rotate_path(p_item,p_world)),
 tip AS (SELECT item FROM path ORDER BY depth DESC LIMIT 1)
 SELECT CASE
  WHEN EXISTS(SELECT 1 FROM path JOIN game_item_bindings b ON b.item_instance_id=path.item
   WHERE b.world_id=p_world AND b.character_id<>p_character) THEN 'locked'
  WHEN h.item_instance_id IS NOT NULL OR EXISTS(
   SELECT 1 FROM game_house_tiles t WHERE t.world_id=p_world AND t.spatial_position=g.spatial_position
  ) THEN 'locked'
  WHEN b.character_id=p_character THEN 'carried'
  WHEN g.item_instance_id IS NOT NULL THEN 'ground'
  ELSE 'stale' END, g.spatial_position
 FROM tip
 LEFT JOIN game_item_container_slots b ON b.item_instance_id=tip.item AND b.world_id=p_world
 LEFT JOIN game_item_house_interior_locations h ON h.item_instance_id=tip.item AND h.world_id=p_world
 LEFT JOIN game_item_ground_locations g ON g.item_instance_id=tip.item AND g.world_id=p_world
  AND g.scope_kind=1 AND g.channel_id=p_channel AND g.map_revision=p_map
$$;

-- Only this mutation function may create its proof row. Its current-xact
-- identity links both arms of the existing instance guard chain to the write.
CREATE FUNCTION game_generic_rotate_item(
 p_session uuid,p_command numeric,p_generation numeric,p_character uuid,p_world uuid,
 p_channel uuid,p_item uuid,p_expected numeric,p_before_key text,p_before_revision text,
 p_after_key text,p_after_revision text,p_map text,p_cell bytea,p_intent bytea)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
 before_row game_item_instances%ROWTYPE;
 location record;
 ancestor_ids uuid[];
 tx uuid;
BEGIN
 PERFORM 1 FROM game_durability_reconnect_sessions s WHERE s.game_session_id=p_session
   AND s.character_id=p_character AND s.world_id=p_world AND s.runtime_scope_kind=1
   AND s.runtime_scope_world_id=p_world AND s.runtime_scope_channel_id=p_channel
   AND s.runtime_scope_house_key IS NULL AND s.current_generation=p_generation
   AND s.session_state IN (1,2) FOR SHARE;
 IF NOT FOUND THEN RETURN false; END IF;

 SELECT ARRAY(SELECT DISTINCT item FROM game_generic_rotate_path(p_item,p_world) ORDER BY item)
  INTO ancestor_ids;
 PERFORM i.item_instance_id FROM game_item_instances i
  WHERE i.world_id=p_world AND i.item_instance_id=ANY(ancestor_ids)
  ORDER BY i.item_instance_id FOR UPDATE OF i;
 IF ancestor_ids IS DISTINCT FROM
  ARRAY(SELECT DISTINCT item FROM game_generic_rotate_path(p_item,p_world) ORDER BY item)
 THEN RETURN false; END IF;

 SELECT * INTO before_row FROM game_item_instances i WHERE i.item_instance_id=p_item;
 IF before_row.item_instance_id IS NULL OR before_row.world_id<>p_world
  OR before_row.lifecycle<>1 OR before_row.quantity<1
  OR before_row.state_revision IS DISTINCT FROM p_expected
  OR before_row.definition_family<>'Item'
  OR before_row.definition_production_key IS DISTINCT FROM p_before_key
  OR before_row.definition_revision_ref IS DISTINCT FROM p_before_revision
  OR p_after_revision IS DISTINCT FROM p_before_revision
  OR EXISTS (SELECT 1 FROM game_item_keys WHERE item_instance_id=p_item)
  OR game_generic_rotate_pair(p_before_key,p_after_key) IS DISTINCT FROM true
 THEN RETURN false; END IF;

 SELECT * INTO location FROM game_generic_rotate_location(p_item,p_world,p_channel,p_character,p_map);
 IF (p_cell IS NULL AND location.custody IS DISTINCT FROM 'carried')
  OR (p_cell IS NOT NULL AND (location.custody IS DISTINCT FROM 'ground'
    OR location.cell IS DISTINCT FROM p_cell))
 THEN RETURN false; END IF;

 tx:=game_character_uuid_v7();
 INSERT INTO game_generic_item_rotate_receipts
  (transaction_id,game_session_id,command_id,connection_generation,character_id,item_instance_id,
   intent,before_item,after_key,after_revision)
 VALUES(tx,p_session,p_command,p_generation,p_character,p_item,p_intent,to_jsonb(before_row),
   p_after_key,p_after_revision);
 UPDATE game_item_instances SET definition_production_key=p_after_key,
  definition_revision_ref=p_after_revision,state_revision=state_revision+1,last_transaction_id=tx
 WHERE item_instance_id=p_item;
 RETURN true;
END $$;

CREATE FUNCTION game_generic_rotate_expected(r game_generic_item_rotate_receipts) RETURNS jsonb
LANGUAGE sql IMMUTABLE STRICT AS $$
 SELECT r.before_item||jsonb_build_object('definition_production_key',r.after_key,
  'definition_revision_ref',r.after_revision,'state_revision',(r.before_item->>'state_revision')::numeric+1,
  'last_transaction_id',r.transaction_id)
$$;

REVOKE ALL ON game_generic_item_rotate_receipts FROM PUBLIC;
GRANT SELECT ON game_generic_item_rotate_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_generic_item_rotate_receipts TO oteryn_game_control;

-- Recover the old command without reopening the placement or requiring the
-- actor to retain access to the furniture after losing the connection.
CREATE FUNCTION game_house_base_decoration_recover_fenced(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_bundle BYTEA,p_command NUMERIC,p_intent BYTEA)
RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE r game_house_base_decoration_receipts%ROWTYPE;
BEGIN
 IF NOT game_node_lock_current_registration(p_node,p_node_revision)
  OR NOT game_item_action_house_current(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house) THEN RETURN 'stale'; END IF;
 PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:house-base:'||p_world::text||':'||p_house,0));
 SELECT * INTO r FROM game_house_base_decoration_receipts
  WHERE game_session_id=p_session AND command_id=p_command AND ordinal=0;
 IF NOT FOUND THEN RETURN NULL; END IF;
 IF r.character_id IS DISTINCT FROM p_character OR r.world_id IS DISTINCT FROM p_world
  OR r.house_key IS DISTINCT FROM p_house OR r.bundle_digest IS DISTINCT FROM p_bundle
  OR r.intent IS DISTINCT FROM p_intent OR r.parent_item_transaction IS NOT NULL
 THEN RETURN 'stale'; END IF;
 RETURN 'committed';
END $$;

DO $rotate$
DECLARE body text; begin_at integer; edit record; signature text;
BEGIN
 FOR edit IN SELECT * FROM (VALUES
  ('game_item_instance_guard()', $before$
 IF TG_OP='UPDATE' AND EXISTS(SELECT 1 FROM game_generic_item_rotate_receipts r
  WHERE r.transaction_id=NEW.last_transaction_id AND r.item_instance_id=OLD.item_instance_id
   AND r.created_xact_id=pg_current_xact_id() AND r.before_item=to_jsonb(OLD)
   AND game_generic_rotate_expected(r)=to_jsonb(NEW))
 THEN RETURN NEW; END IF;
$before$),
  ('game_item_instance_change_proven()', $after$
 IF EXISTS(SELECT 1 FROM game_generic_item_rotate_receipts r
  WHERE r.transaction_id=NEW.last_transaction_id AND r.item_instance_id=NEW.item_instance_id
   AND r.created_xact_id=pg_current_xact_id() AND game_generic_rotate_expected(r)=to_jsonb(NEW))
 THEN RETURN NULL; END IF;
$after$)
 ) AS chain(fn,arm) LOOP
  body:=pg_get_functiondef(edit.fn::regprocedure);
  begin_at:=regexp_instr(body,'\mBEGIN\M',1,1,0,'i');
  IF begin_at=0 THEN RAISE EXCEPTION 'missing rotation guard insertion point in %',edit.fn; END IF;
  EXECUTE overlay(body placing E'BEGIN\n'||edit.arm from begin_at for 5);
 END LOOP;
 FOREACH signature IN ARRAY ARRAY[
   'game_generic_rotate_pair(text,text)','game_generic_rotate_path(uuid,uuid)',
   'game_generic_rotate_location(uuid,uuid,uuid,uuid,text)',
   'game_generic_rotate_item(uuid,numeric,numeric,uuid,uuid,uuid,uuid,numeric,text,text,text,text,text,bytea,bytea)',
   'game_generic_rotate_expected(game_generic_item_rotate_receipts)',
   'game_house_base_decoration_recover_fenced(uuid,uuid,numeric,numeric,numeric,uuid,numeric,uuid,text,bytea,numeric,bytea)'
 ] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
 END LOOP;
END $rotate$;

GRANT EXECUTE ON FUNCTION game_generic_rotate_expected(game_generic_item_rotate_receipts)
 TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_generic_rotate_location(uuid,uuid,uuid,uuid,text)
 TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_generic_rotate_item(uuid,numeric,numeric,uuid,uuid,uuid,uuid,numeric,text,text,text,text,text,bytea,bytea)
 TO oteryn_game_runtime;

GRANT EXECUTE ON FUNCTION game_house_base_decoration_recover_fenced(uuid,uuid,numeric,numeric,numeric,uuid,numeric,uuid,text,bytea,numeric,bytea)
 TO oteryn_game_runtime,oteryn_game_control;
