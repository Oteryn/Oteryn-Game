-- Retained receipts keep their original identity bindings. New receipts also
-- record the writer fence, since current session rows can advance independently.
ALTER TABLE game_house_base_decoration_receipts ADD COLUMN original_fence NUMERIC[],
 ADD COLUMN command_type BIGINT;
ALTER TABLE game_quick_loot_receipts ADD COLUMN original_fence BYTEA, ADD COLUMN command_type BIGINT;
ALTER TABLE game_cake_bite_receipts ADD COLUMN original_fence NUMERIC[],
 ADD COLUMN original_channel_id UUID;
ALTER TABLE game_item_condition_potion_receipts ADD COLUMN wire_intent BYTEA,
 ADD COLUMN original_lease NUMERIC;

CREATE FUNCTION game_cake_bite_bind_original_fence() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER
SET search_path FROM CURRENT AS $$
BEGIN
 SELECT ARRAY[current_generation,character_lease_generation,scope_ownership_generation],runtime_scope_channel_id
 INTO NEW.original_fence,NEW.original_channel_id
 FROM game_durability_reconnect_sessions
 WHERE game_session_id=NEW.game_session_id AND character_id=NEW.character_id
  AND world_id=NEW.world_id AND runtime_scope_kind=1;
 RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_cake_bite_bind_original_fence() FROM PUBLIC;
CREATE TRIGGER game_cake_bite_original_fence BEFORE INSERT ON game_cake_bite_receipts
 FOR EACH ROW EXECUTE FUNCTION game_cake_bite_bind_original_fence();

-- Furniture wrap and destroy retain their current session identity checks.
CREATE FUNCTION game_item_action_observe_house_current(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT)
RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT EXISTS(
  SELECT 1 FROM game_durability_reconnect_sessions s
  JOIN game_runtime_scope_assignments a ON a.scope_key=game_house_scope_key(s.world_id,s.runtime_scope_house_key)
  JOIN game_character_roots r ON r.character_id=s.character_id
  WHERE s.game_session_id=p_session AND s.character_id=p_character
   AND s.current_generation=p_connection AND s.character_lease_generation=p_lease
   AND s.session_state IN(1,2) AND s.world_id=p_world AND s.runtime_scope_kind=2
   AND s.runtime_scope_world_id=s.world_id AND s.runtime_scope_channel_id IS NULL
   AND s.runtime_scope_house_key=p_house AND s.runtime_scope_instance_id=game_house_scope_instance_id(s.world_id,p_house)
   AND s.scope_ownership_generation=p_scope AND a.scope_kind=2 AND a.world_id=s.world_id
   AND a.house_key=p_house AND a.state=1 AND a.ownership_generation=s.scope_ownership_generation
   AND a.holder_node_id=p_node AND a.holder_registration_revision=p_node_revision
   AND r.account_id=s.account_id AND r.world_id=s.world_id AND r.lifecycle=1
 )
$$;

-- House rotation writers tag their intent with the command type. These tags
-- start with zero, which is an invalid field tag in a House USE payload.
CREATE FUNCTION game_house_action_type(p_intent BYTEA)
RETURNS BIGINT LANGUAGE sql IMMUTABLE STRICT SET search_path FROM CURRENT AS $$
 SELECT CASE substring(p_intent FROM 1 FOR 4)
  WHEN decode('000002da','hex') THEN 730
  WHEN decode('00001942','hex') THEN 6466
  ELSE 2 END
$$;
REVOKE ALL ON FUNCTION game_house_action_type(BYTEA) FROM PUBLIC;

-- Read the ordinal zero receipt before choosing the replay or writer fence.
CREATE FUNCTION game_house_base_decoration_receipt(
 p_session UUID,p_command NUMERIC,p_character UUID,p_world UUID,p_house TEXT,p_bundle BYTEA,p_intent BYTEA,
 p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC)
RETURNS TEXT LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT CASE WHEN r.character_id=p_character AND r.world_id=p_world AND r.house_key=p_house
  AND r.bundle_digest=p_bundle AND r.intent=p_intent AND r.parent_item_transaction IS NULL
  AND r.original_fence=ARRAY[p_connection,p_lease,p_scope]
  THEN 'committed' ELSE 'stale' END
 FROM game_house_base_decoration_receipts r
 WHERE r.game_session_id=p_session AND r.command_id=p_command AND r.ordinal=0
$$;

CREATE OR REPLACE FUNCTION game_house_base_decoration_replay_fenced(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_bundle BYTEA,p_command NUMERIC,p_intent BYTEA)
RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE replay TEXT;
BEGIN
 replay:=game_house_base_decoration_receipt(p_session,p_command,p_character,p_world,p_house,p_bundle,p_intent,
  p_connection,p_lease,p_scope);
 IF replay IS NOT NULL THEN RETURN replay; END IF;
 IF NOT game_house_base_decoration_authorize(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house) THEN RETURN 'stale'; END IF;
 RETURN game_house_base_decoration_receipt(p_session,p_command,p_character,p_world,p_house,p_bundle,p_intent,
  p_connection,p_lease,p_scope);
END $$;

CREATE OR REPLACE FUNCTION game_house_base_decoration_set_fenced(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_bundle BYTEA,p_command NUMERIC,
 p_placement NUMERIC,p_expected NUMERIC,p_before TEXT,p_after TEXT,p_intent BYTEA,p_position BYTEA)
RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE d game_house_base_decorations%ROWTYPE; replay TEXT; receipt UUID; had_state BOOLEAN;
 spec JSONB; instant BIGINT; deadline BIGINT;
BEGIN
 IF p_bundle IS NULL OR octet_length(p_bundle)<>32 OR p_command IS NULL
  OR p_command NOT BETWEEN 1 AND 18446744073709551615 OR p_command<>trunc(p_command)
  OR p_placement IS NULL OR p_placement NOT BETWEEN 1 AND 281474976710655 OR p_placement<>trunc(p_placement)
  OR p_expected IS NULL OR p_expected NOT BETWEEN 0 AND 18446744073709551614 OR p_expected<>trunc(p_expected)
  OR p_intent IS NULL OR octet_length(p_intent) NOT BETWEEN 1 AND 529
  OR p_position IS NULL OR octet_length(p_position)<>12 THEN
 IF NOT game_house_base_decoration_authorize(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house) THEN RETURN 'stale'; END IF;
  RETURN 'invalid';
 END IF;
 replay:=game_house_base_decoration_replay_fenced(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house,p_bundle,p_command,p_intent);
 IF replay IS NOT NULL THEN RETURN replay; END IF;

 -- Admission's relation locks precede this House-specific serialization in the Rust owner.
 PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:house-base:'||p_world::text||':'||p_house,0));
 replay:=game_house_base_decoration_receipt(p_session,p_command,p_character,p_world,p_house,p_bundle,p_intent,
  p_connection,p_lease,p_scope);
 IF replay IS NOT NULL THEN RETURN replay; END IF;
 IF game_house_access_tile(p_world,p_house,p_position) IS DISTINCT FROM TRUE
  OR game_house_base_decoration_pair(p_before,p_after) IS DISTINCT FROM TRUE THEN RETURN 'invalid'; END IF;
 PERFORM game_house_base_decoration_expire_fenced(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house,p_bundle);
 SELECT * INTO d FROM game_house_base_decorations WHERE world_id=p_world AND house_key=p_house
  AND bundle_digest=p_bundle AND placement_key=p_placement FOR UPDATE;
 had_state:=FOUND;
 IF (had_state AND (d.revision<>p_expected OR d.definition_key<>p_before))
  OR (NOT had_state AND p_expected<>0) THEN RETURN 'stale'; END IF;
 -- Crystal game.cpp:3054-3057 returns the original Item for a missing requested type.
 -- Such a source-qualified no-op must not create a revision or an overlay record.
 IF p_before=p_after THEN RETURN 'committed'; END IF;
 IF NOT had_state AND (SELECT count(*) FROM game_house_base_decorations WHERE world_id=p_world
  AND house_key=p_house AND bundle_digest=p_bundle)>=2000 THEN RETURN 'exhausted'; END IF;
 instant:=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
 spec:=game_house_base_decay_spec(p_after);
 IF spec IS NOT NULL THEN
  IF spec->>'static_rotation' IS DISTINCT FROM 'true' THEN RETURN 'invalid'; END IF;
  -- Crystal Item::setID item.cpp:430-451 and Decay::startDecay decay.cpp:29-54:
  -- these source variants have stopTime=false, so rotation resets the target duration.
  deadline:=instant+(spec->>'duration_ms')::bigint;
 ELSE deadline:=NULL; END IF;
 INSERT INTO game_house_base_decoration_receipts(game_session_id,command_id,character_id,world_id,house_key,
  bundle_digest,placement_key,before_key,after_key,before_revision,before_deadline_ms,after_deadline_ms,sampled_at_ms,intent,original_fence,command_type)
 VALUES(p_session,p_command,p_character,p_world,p_house,p_bundle,p_placement,p_before,p_after,p_expected,
  CASE WHEN had_state THEN d.decay_deadline_ms ELSE NULL END,deadline,instant,p_intent,ARRAY[p_connection,p_lease,p_scope],game_house_action_type(p_intent))
 RETURNING transaction_id INTO receipt;
 IF had_state THEN
  UPDATE game_house_base_decorations SET definition_key=p_after,revision=p_expected+1,decay_deadline_ms=deadline,last_transaction_id=receipt
   WHERE world_id=p_world AND house_key=p_house AND bundle_digest=p_bundle AND placement_key=p_placement;
 ELSE
  INSERT INTO game_house_base_decorations(world_id,house_key,bundle_digest,placement_key,definition_key,revision,decay_deadline_ms,last_transaction_id)
  VALUES(p_world,p_house,p_bundle,p_placement,p_after,p_expected+1,deadline,receipt);
 END IF;
 RETURN 'committed';
END $$;

CREATE OR REPLACE FUNCTION game_house_base_decoration_recover_fenced(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_bundle BYTEA,p_command NUMERIC,p_intent BYTEA)
RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE replay TEXT;
BEGIN
 replay:=game_house_base_decoration_receipt(p_session,p_command,p_character,p_world,p_house,p_bundle,p_intent,
  p_connection,p_lease,p_scope);
 IF replay IS NOT NULL THEN RETURN replay; END IF;
 IF NOT game_node_lock_current_registration(p_node,p_node_revision)
  OR NOT game_item_action_house_current(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house) THEN RETURN 'stale'; END IF;
 PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:house-base:'||p_world::text||':'||p_house,0));
 RETURN game_house_base_decoration_receipt(p_session,p_command,p_character,p_world,p_house,p_bundle,p_intent,
  p_connection,p_lease,p_scope);
END $$;

DO $migration$
DECLARE signature TEXT;
BEGIN
 FOREACH signature IN ARRAY ARRAY[
  'game_cake_bite_bind_original_fence()',
  'game_item_action_observe_house_current(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT)',
  'game_house_base_decoration_receipt(UUID,NUMERIC,UUID,UUID,TEXT,BYTEA,BYTEA,NUMERIC,NUMERIC,NUMERIC)',
  'game_house_base_decoration_replay_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,NUMERIC,BYTEA)',
  'game_house_base_decoration_set_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,NUMERIC,NUMERIC,NUMERIC,TEXT,TEXT,BYTEA,BYTEA)',
  'game_house_base_decoration_recover_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,NUMERIC,BYTEA)'
 ] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
 END LOOP;
END $migration$;

GRANT EXECUTE ON FUNCTION
 game_item_action_observe_house_current(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT),
 game_house_base_decoration_replay_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,NUMERIC,BYTEA),
 game_house_base_decoration_set_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,NUMERIC,NUMERIC,NUMERIC,TEXT,TEXT,BYTEA,BYTEA)
 TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION
 game_house_base_decoration_recover_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,NUMERIC,BYTEA)
 TO oteryn_game_runtime,oteryn_game_control;
-- Channel rotation binds a typed wire command to the existing item or terrain
-- receipt in the same transaction. Terrain receipts from other writers are
-- outside this projection.
CREATE TABLE game_channel_rotation_bindings (
 game_session_id UUID NOT NULL,
 command_id NUMERIC(20,0) NOT NULL,
 command_type BIGINT NOT NULL CHECK(command_type IN (2,6466)),
 original_fence BYTEA NOT NULL,
 PRIMARY KEY(game_session_id,command_id)
);
CREATE TRIGGER game_channel_rotation_bindings_immutable
 BEFORE UPDATE OR DELETE OR TRUNCATE ON game_channel_rotation_bindings
 FOR EACH STATEMENT EXECUTE FUNCTION game_item_immutable();
GRANT SELECT, INSERT ON game_channel_rotation_bindings TO oteryn_game_runtime;

-- A known command ID guards the writer even when its receipt cannot replay.
-- In particular, no current authority can supply a missing original fence.
CREATE FUNCTION game_item_route_receipt(
 p_session UUID,p_command NUMERIC,p_character UUID,p_world UUID,p_channel UUID,p_instance UUID,
 p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,p_fence BYTEA,
 p_command_type BIGINT,p_wire BYTEA)
RETURNS TABLE(kind TEXT,payload BYTEA,effects JSONB,recipe TEXT)
LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT CASE WHEN r.character_id=p_character AND r.world_id=p_world
  AND p_instance=game_house_scope_instance_id(r.world_id,r.source_location->'house'->>'house_key')
  AND game_house_action_type(r.intent)=p_command_type
  AND CASE WHEN p_command_type=2 THEN r.intent ELSE substring(r.intent FROM 5) END=p_wire
  AND r.audit_context @> jsonb_build_object('connection_generation',p_connection,
   'lease_generation',p_lease,'scope_generation',p_scope)
  THEN 'house' ELSE 'stale' END,NULL::bytea,r.effects,r.recipe
 FROM game_item_consume_transform_records r
 WHERE p_command_type IN (2,730,6466) AND r.game_session_id=p_session AND r.command_id=p_command
  AND r.source_kind=5
 UNION ALL
 SELECT CASE WHEN r.character_id=p_character AND r.world_id=p_world
  AND r.command_type=p_command_type AND p_instance=game_house_scope_instance_id(r.world_id,r.house_key)
  AND CASE WHEN p_command_type=2 THEN r.intent ELSE substring(r.intent FROM 5) END=p_wire
  AND r.original_fence=ARRAY[p_connection,p_lease,p_scope]
  THEN 'use' ELSE 'stale' END,NULL,NULL,NULL
 FROM game_house_base_decoration_receipts r
 WHERE p_command_type IN (2,730,6466) AND r.game_session_id=p_session AND r.command_id=p_command
  AND r.ordinal=0 AND r.parent_item_transaction IS NULL
 UNION ALL
 SELECT CASE WHEN r.character_id=p_character AND r.world_id=p_world AND r.original_channel_id=p_channel
  AND r.intent=p_wire AND r.original_fence=ARRAY[p_connection,p_lease,p_scope]
  THEN 'use' ELSE 'stale' END,NULL,NULL,NULL
 FROM game_cake_bite_receipts r
 WHERE p_command_type=2 AND r.game_session_id=p_session AND r.command_id=p_command
 UNION ALL
 SELECT CASE WHEN r.character_id=p_character AND r.command_type=p_command_type
  AND r.original_fence=p_fence AND r.request=p_wire
  THEN 'payload' ELSE 'stale' END,r.result,NULL,NULL
 FROM game_quick_loot_receipts r
 WHERE p_command_type IN (114,6345,6376,6377) AND r.game_session_id=p_session AND r.command_id=p_command
 UNION ALL
 SELECT CASE WHEN r.character_id=p_character AND r.world_id=p_world
  AND ((p_channel IS NOT NULL AND r.channel_id=p_channel)
    OR (p_instance IS NOT NULL AND r.activity_instance_id=p_instance))
  AND r.expected_session_generation=p_connection AND r.runtime_scope_ownership_generation=p_scope
  AND p.original_lease=p_lease AND p.wire_intent=p_wire
  THEN 'potion' ELSE 'stale' END,NULL,NULL,p.condition_key
 FROM game_item_use_records r
 JOIN game_item_condition_potion_receipts p USING(transaction_id)
 WHERE p_command_type=2 AND r.game_session_id=p_session AND r.command_id=p_command
 UNION ALL
 SELECT CASE WHEN r.character_id=p_character AND b.command_type=p_command_type
  AND b.original_fence=p_fence AND r.intent=p_wire
  THEN 'use' ELSE 'stale' END,NULL,NULL,NULL
 FROM game_generic_item_rotate_receipts r
 LEFT JOIN game_channel_rotation_bindings b USING(game_session_id,command_id)
 WHERE p_command_type IN (2,6466) AND r.game_session_id=p_session AND r.command_id=p_command
  AND (p_command_type=6466 OR b.command_type IS NOT NULL)
 UNION ALL
 SELECT CASE WHEN r.character_id=p_character AND b.command_type=p_command_type
  AND b.original_fence=p_fence AND r.intent=p_wire
  THEN 'use' ELSE 'stale' END,NULL,NULL,NULL
 FROM game_terrain_tool_receipts r
 JOIN game_channel_rotation_bindings b USING(game_session_id,command_id)
 WHERE p_command_type IN (2,6466) AND r.game_session_id=p_session AND r.command_id=p_command
$$;

DO $route_receipt$
DECLARE signature TEXT:='game_item_route_receipt(UUID,NUMERIC,UUID,UUID,UUID,UUID,NUMERIC,NUMERIC,NUMERIC,BYTEA,BIGINT,BYTEA)';
BEGIN
 EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
 EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
 EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime,oteryn_game_control',signature);
END $route_receipt$;

-- Furniture wrap and destroy retain exact command outcomes through their other
-- placement, timed-state and disposition migrations.
CREATE FUNCTION game_house_furniture_wrap_replay(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_command NUMERIC,
 p_item UUID,p_acl NUMERIC,p_action SMALLINT,p_intent BYTEA)
RETURNS NUMERIC LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE r game_house_furniture_wrap_evidence%ROWTYPE; a RECORD;
BEGIN
 SELECT * INTO r FROM game_house_furniture_wrap_evidence WHERE game_session_id=p_session AND command_id=p_command;
 IF NOT FOUND THEN RETURN NULL; END IF;
 IF NOT game_item_action_observe_house_current(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house) THEN RAISE EXCEPTION 'PODIUM_STALE_SESSION'; END IF;
 SELECT q.*,count(*) OVER() AS grant_count INTO a FROM game_house_access(p_world,p_house,p_character) q;
 IF NOT FOUND OR a.grant_count<>1 OR a.content_fenced IS DISTINCT FROM false OR a.role IS NULL OR a.role NOT IN('OWNER','SUBOWNER')
  THEN RAISE EXCEPTION 'WRAP_NO_ACCESS'; END IF;
 IF a.acl_revision IS DISTINCT FROM p_acl OR r.intent IS DISTINCT FROM p_intent
  OR r.character_id IS DISTINCT FROM p_character OR r.world_id IS DISTINCT FROM p_world OR r.house_key IS DISTINCT FROM p_house
  OR r.item_instance_id IS DISTINCT FROM p_item OR r.action IS DISTINCT FROM p_action
  THEN RAISE EXCEPTION 'WRAP_STALE'; END IF;
 RETURN (r.before_item->>'state_revision')::numeric+1;
END $$;

CREATE FUNCTION game_house_furniture_destroy_replay(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_command NUMERIC,p_input JSONB)
RETURNS JSONB LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE r game_house_furniture_destroy_receipts%ROWTYPE;
BEGIN
 SELECT * INTO r FROM game_house_furniture_destroy_receipts WHERE game_session_id=p_session AND command_id=p_command;
 IF NOT FOUND THEN RETURN NULL; END IF;
 IF NOT game_item_action_observe_house_current(p_session,p_character,p_connection,p_lease,p_scope,
   p_node,p_node_revision,p_world,p_house) THEN RETURN jsonb_build_object('status','STALE'); END IF;
 IF NOT EXISTS(SELECT 1 FROM game_house_properties WHERE world_id=p_world AND house_key=p_house)
  THEN RETURN jsonb_build_object('status','NO_ACCESS'); END IF;
 IF r.character_id IS DISTINCT FROM p_character OR r.world_id IS DISTINCT FROM p_world OR r.house_key IS DISTINCT FROM p_house
  OR r.source IS DISTINCT FROM (p_input->>'source')::uuid OR r.target IS DISTINCT FROM (p_input->>'target')::uuid
  OR r.input->'source_definition' IS DISTINCT FROM p_input->'source_definition'
  OR r.input->'target_definition' IS DISTINCT FROM p_input->'target_definition'
  THEN RETURN jsonb_build_object('status','STALE'); END IF;
 RETURN jsonb_build_object('status','COMMITTED','outcome',r.outcome,'receipt',r.transaction_id,
  'remains',r.remains_item->>'item_instance_id');
END $$;

DO $furniture$
DECLARE body TEXT; signature TEXT; before_fence TEXT; old_replay TEXT; replay TEXT; declaration TEXT;
BEGIN
 FOREACH signature IN ARRAY ARRAY[
  'game_house_furniture_wrap(uuid,uuid,numeric,numeric,numeric,uuid,numeric,uuid,text,numeric,uuid,numeric,numeric,smallint,bytea,bytea,text,integer,text)',
  'game_house_furniture_destroy(uuid,uuid,numeric,numeric,numeric,uuid,numeric,uuid,text,numeric,jsonb)'
 ] LOOP
  -- pg_get_functiondef emits CREATE OR REPLACE with the current signature, security and path.
  body:=pg_get_functiondef(signature::regprocedure);
  IF signature LIKE 'game_house_furniture_wrap(%' THEN
   declaration:='r game_house_furniture_wrap_receipts%ROWTYPE;';
   before_fence:=E' PERFORM game_house_podium_fence(p_session,p_character,p_connection,p_lease,p_scope,p_node,p_node_revision,p_world,p_house);';
   old_replay:=$old$ SELECT * INTO r FROM game_house_furniture_wrap_evidence WHERE game_session_id=p_session AND command_id=p_command;
 IF FOUND THEN
  IF r.intent IS DISTINCT FROM p_intent OR r.character_id<>p_character OR r.world_id<>p_world OR r.house_key<>p_house
   OR r.item_instance_id<>p_item OR r.action<>p_action THEN RAISE EXCEPTION 'WRAP_STALE'; END IF;
  RETURN (r.before_item->>'state_revision')::numeric+1;
 END IF;$old$;
   replay:=$replay$ replayed:=game_house_furniture_wrap_replay(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house,p_command,p_item,p_acl,p_action,p_intent);
 IF replayed IS NOT NULL THEN RETURN replayed; END IF;$replay$;
   body:=replace(body,declaration,'replayed NUMERIC;');
  ELSE
   declaration:='r game_house_furniture_destroy_receipts%ROWTYPE;';
   before_fence:=' -- Session, Character, House, then UUID-sorted items. Replay retains the current session fence.';
   old_replay:=$old$ SELECT * INTO r FROM game_house_furniture_destroy_receipts WHERE game_session_id=p_session AND command_id=p_command;
 IF FOUND THEN
  IF r.character_id<>p_character OR r.world_id<>p_world OR r.house_key<>p_house
   OR r.source IS DISTINCT FROM source_id OR r.target IS DISTINCT FROM target_id
   OR r.input->'source_definition' IS DISTINCT FROM p_input->'source_definition'
   OR r.input->'target_definition' IS DISTINCT FROM p_input->'target_definition'
   THEN RETURN jsonb_build_object('status','STALE'); END IF;
  RETURN jsonb_build_object('status','COMMITTED','outcome',r.outcome,'receipt',r.transaction_id,
   'remains',r.remains_item->>'item_instance_id');
 END IF;$old$;
   replay:=$replay$ replayed:=game_house_furniture_destroy_replay(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house,p_command,p_input);
 IF replayed IS NOT NULL THEN RETURN replayed; END IF;$replay$;
   body:=replace(body,declaration,'replayed JSONB;');
  END IF;
  IF strpos(body,before_fence)=0 OR strpos(body,old_replay)=0 OR strpos(body,declaration)<>0 THEN
   RAISE EXCEPTION 'missing furniture command replay boundary in %',signature;
  END IF;
  EXECUTE replace(replace(body,before_fence,replay||E'\n'||before_fence),old_replay,replay);
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
  EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime',signature);
 END LOOP;
 FOREACH signature IN ARRAY ARRAY[
  'game_house_furniture_wrap_replay(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,NUMERIC,UUID,NUMERIC,SMALLINT,BYTEA)',
  'game_house_furniture_destroy_replay(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,NUMERIC,JSONB)'
 ] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
 END LOOP;
END $furniture$;
GRANT EXECUTE ON FUNCTION game_house_furniture_wrap_replay(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,NUMERIC,UUID,NUMERIC,SMALLINT,BYTEA)
 TO oteryn_game_runtime;
