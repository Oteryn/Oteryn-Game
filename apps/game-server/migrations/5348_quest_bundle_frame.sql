-- A quest context of a bundle Channel carries the bundle frame of the active
-- reset map, while the activation retains the entry frame (2607, 2731 pattern).
-- An item dropped there carries the same frame. Replace only that predicate in
-- the three quest guards and the two floor drop guards that compare the frame.
CREATE FUNCTION game_quest_context_frame_current(
 p_world UUID,p_context JSONB,p_server BYTEA,p_client BYTEA,p_activation_frame BYTEA
) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT coalesce(p_context->'placement_context'=(SELECT jsonb_agg(get_byte(p_activation_frame,b.n) ORDER BY b.n)
   FROM generate_series(0,octet_length(p_activation_frame)-1) AS b(n)),false)
  OR EXISTS(SELECT 1 FROM game_world_reset_active active JOIN game_world_reset_epochs epoch USING(world_id,reset_epoch)
   WHERE active.world_id=p_world AND active.reset_epoch::text=p_context->>'reset_epoch'
    AND epoch.server_digest=p_server AND epoch.client_digest=p_client
    AND epoch.map_revision=p_context->>'map_revision' AND epoch.map_revision ~ '^sha256:[0-9a-f]{64}$'
    AND p_context->'placement_context'=(SELECT jsonb_agg(get_byte(game_elemental_bundle_frame(p_world,epoch.map_revision),b.n) ORDER BY b.n)
     FROM generate_series(0,31) AS b(n)))
$$;
CREATE FUNCTION game_floor_ground_frame_current(
 p_world UUID,p_ground JSONB,p_server BYTEA,p_client BYTEA,p_activation_frame BYTEA
) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT coalesce(p_ground->>'native_room_placement_context'='\x'||encode(p_activation_frame,'hex'),false)
  OR EXISTS(SELECT 1 FROM game_world_reset_active active JOIN game_world_reset_epochs epoch USING(world_id,reset_epoch)
   WHERE active.world_id=p_world AND epoch.server_digest=p_server AND epoch.client_digest=p_client
    AND epoch.map_revision=p_ground->>'map_revision' AND epoch.map_revision ~ '^sha256:[0-9a-f]{64}$'
    AND p_ground->>'native_room_placement_context'='\x'||encode(game_elemental_bundle_frame(p_world,epoch.map_revision),'hex'))
$$;
DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_floor_ground_frame_current(UUID,JSONB,BYTEA,BYTEA,BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_quest_context_frame_current(UUID,JSONB,BYTEA,BYTEA,BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_quest_context_frame_current(UUID,JSONB,BYTEA,BYTEA,BYTEA),game_floor_ground_frame_current(UUID,JSONB,BYTEA,BYTEA,BYTEA) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_context_frame_current(UUID,JSONB,BYTEA,BYTEA,BYTEA),game_floor_ground_frame_current(UUID,JSONB,BYTEA,BYTEA,BYTEA) TO oteryn_game_runtime,oteryn_game_control;

DO $migration$
DECLARE name TEXT; world TEXT; context TEXT; predecessor TEXT; successor TEXT; body TEXT;
BEGIN
 FOR name,world,context IN SELECT * FROM (VALUES
  ('game_carried_step_admit()','NEW.world_id','NEW.context'),
  ('game_shared_switch_admit()','NEW.world_id','NEW.context'),
  ('game_quest_timer_source_current(uuid,text,uuid,uuid,uuid,uuid,numeric)','p_world','l.context')
 ) AS patches(name,world,context) LOOP
  predecessor:='(SELECT jsonb_agg(get_byte(a.frame_binding_digest,n) ORDER BY n) FROM generate_series(0,octet_length(a.frame_binding_digest)-1) n)='||context||'->''placement_context''';
  successor:=format('game_quest_context_frame_current(%s,%s,a.server_artifact_digest,a.client_artifact_digest,a.frame_binding_digest)',world,context);
  body:=pg_get_functiondef(format('%I.%s',current_schema(),name)::regprocedure);
  IF length(body)-length(replace(body,predecessor,''))<>length(predecessor)
  THEN RAISE EXCEPTION 'quest frame predecessor must occur exactly once: %',name; END IF;
  EXECUTE replace(body,predecessor,successor);
 END LOOP;
 predecessor:=$frame$first_ground->>'native_room_placement_context'='\x'||encode(a.frame_binding_digest,'hex')$frame$;
 successor:='game_floor_ground_frame_current(m.world_id,first_ground,a.server_artifact_digest,a.client_artifact_digest,a.frame_binding_digest)';
 FOREACH name IN ARRAY ARRAY['game_floor_assembly_admit()','game_floor_transform_admit()'] LOOP
  body:=pg_get_functiondef(format('%I.%s',current_schema(),name)::regprocedure);
  IF length(body)-length(replace(body,predecessor,''))<>length(predecessor)
  THEN RAISE EXCEPTION 'floor frame predecessor must occur exactly once: %',name; END IF;
  EXECUTE replace(body,predecessor,successor);
 END LOOP;
END $migration$;
