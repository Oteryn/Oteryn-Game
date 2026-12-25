-- A reset can carry the current House catalogue through a same-content epoch
-- change. Each array element names one durable tile with its exact House key
-- and lowercase hex spatial-position bytes. Custody must remain on those tiles.
CREATE OR REPLACE FUNCTION game_world_reset_house_qualified(p_world UUID,p_tiles JSONB,p_bundle BOOLEAN)
RETURNS BOOLEAN LANGUAGE plpgsql AS $$
BEGIN
 IF jsonb_typeof(p_tiles) IS DISTINCT FROM 'array' THEN RETURN FALSE; END IF;
 IF p_tiles='[]'::jsonb THEN
  RETURN NOT EXISTS(SELECT 1 FROM game_house_ownership WHERE world_id=p_world)
     AND NOT EXISTS(SELECT 1 FROM game_item_house_interior_locations WHERE world_id=p_world);
 END IF;
 RETURN (p_bundle OR NOT EXISTS(
  WITH supplied AS (SELECT value AS tile FROM jsonb_array_elements(p_tiles)),
  installed AS (
   SELECT jsonb_build_object('house_key',house_key,'spatial_position',encode(spatial_position,'hex')) AS tile
   FROM game_house_tiles WHERE world_id=p_world
  )
  (SELECT tile FROM supplied EXCEPT ALL SELECT tile FROM installed)
  UNION ALL
  (SELECT tile FROM installed EXCEPT ALL SELECT tile FROM supplied)
 )) AND NOT EXISTS(
  SELECT 1 FROM game_house_ownership o WHERE o.world_id=p_world
   AND NOT EXISTS(SELECT 1 FROM game_house_tiles t WHERE (t.world_id,t.house_key)=(o.world_id,o.house_key))
 ) AND NOT EXISTS(
  SELECT 1 FROM game_item_house_interior_locations l WHERE l.world_id=p_world
   AND NOT EXISTS(SELECT 1 FROM game_house_tiles t
    WHERE (t.world_id,t.house_key,t.spatial_position)=(l.world_id,l.house_key,l.spatial_position))
 );
END $$;
REVOKE ALL ON FUNCTION game_world_reset_house_qualified(UUID,JSONB,BOOLEAN) FROM PUBLIC;

-- Bundle resets retain the independently imported catalogue. Native resets
-- with Houses must carry the exact installed tiles across a same-content epoch.
CREATE FUNCTION game_world_reset_house_matches(
 p_world UUID,p_epoch NUMERIC,p_target BYTEA,p_map TEXT,p_server BYTEA,
 p_client BYTEA,p_frame BYTEA,p_tiles JSONB
) RETURNS BOOLEAN LANGUAGE sql VOLATILE STRICT AS $$
 SELECT (
  game_world_reset_house_catalogue_matches(p_world,p_epoch,p_target,p_map,p_server,p_tiles)
  OR (p_target=p_server AND p_tiles<>'[]'::jsonb AND NOT EXISTS(
   SELECT 1 FROM game_world_reset_bundle_house_catalogues c
   WHERE p_map='sha256:'||encode(c.bundle_digest,'hex')))
 ) AND game_world_reset_house_qualified(p_world,p_tiles,p_target<>p_server)
 AND (p_tiles='[]'::jsonb OR (p_target<>p_server
   AND NOT EXISTS(SELECT 1 FROM game_house_ownership WHERE world_id=p_world)
   AND NOT EXISTS(SELECT 1 FROM game_item_house_interior_locations WHERE world_id=p_world))
  OR EXISTS(
  SELECT 1 FROM game_world_reset_epochs e
  WHERE e.world_id=p_world AND e.reset_epoch=p_epoch
   AND (e.target_digest,e.map_revision,e.server_digest,e.client_digest,e.frame_digest)
    =(p_target,p_map,p_server,p_client,p_frame)
 ));
$$;
REVOKE ALL ON FUNCTION game_world_reset_house_matches(UUID,NUMERIC,BYTEA,TEXT,BYTEA,BYTEA,BYTEA,JSONB) FROM PUBLIC;

-- Reuse the same House guard from Rust without granting access to custody.
-- The runtime already has SELECT on the reset jobs returned here.
CREATE OR REPLACE FUNCTION game_world_reset_house_preflight(p_world UUID,p_epoch NUMERIC)
RETURNS SETOF game_world_reset_jobs LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE job game_world_reset_jobs%ROWTYPE;
BEGIN
 SELECT * INTO job FROM game_world_reset_jobs WHERE world_id=p_world AND reset_epoch=p_epoch FOR UPDATE;
 IF NOT FOUND THEN RETURN; END IF;
 LOCK TABLE game_house_properties,game_house_ownership,game_house_tiles,game_item_house_interior_locations IN SHARE MODE;
 IF game_world_reset_house_matches(
      p_world,p_epoch,job.target_digest,job.target_map_revision,job.target_server_digest,
      job.target_client_digest,job.target_frame_digest,job.target_house_tiles) THEN
  RETURN NEXT job;
 END IF;
END $$;
REVOKE ALL ON FUNCTION game_world_reset_house_preflight(UUID,NUMERIC) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_world_reset_house_preflight(UUID,NUMERIC) TO oteryn_game_runtime;

-- Extend the installed CREATE OR REPLACE definitions, retaining their transaction
-- boundaries, search paths, ACLs and the Berlin calendar change from 0562.
DO $$
DECLARE
 procedure REGPROCEDURE;
 definition TEXT;
 old_guard TEXT;
 new_guard TEXT;
 old_activation_guard TEXT;
 old_lock CONSTANT TEXT := 'LOCK TABLE game_item_house_interior_locations IN SHARE MODE;';
 new_lock CONSTANT TEXT := 'LOCK TABLE game_house_properties,game_house_ownership,game_house_tiles,game_item_house_interior_locations IN SHARE MODE;';
 custody_refusal CONSTANT TEXT := $guard$EXISTS(SELECT 1 FROM game_item_house_interior_locations WHERE world_id=p_world)
  OR EXISTS(SELECT 1 FROM game_house_ownership WHERE world_id=p_world)$guard$;
BEGIN
 EXECUTE format('ALTER FUNCTION game_world_reset_house_qualified(UUID,JSONB,BOOLEAN) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_world_reset_house_matches(UUID,NUMERIC,BYTEA,TEXT,BYTEA,BYTEA,BYTEA,JSONB) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_world_reset_house_preflight(UUID,NUMERIC) SET search_path=pg_catalog,%I,pg_temp',current_schema());

 FOREACH procedure IN ARRAY ARRAY[
  'game_world_reset_publish(uuid,numeric,bytea,text,bytea,bytea,bytea,jsonb,numeric)'::regprocedure,
  'game_world_reset_activate(uuid,numeric,bytea,bytea,text,bytea,bytea,bytea,uuid,numeric)'::regprocedure
 ] LOOP
  SELECT pg_get_functiondef(procedure) INTO STRICT definition;
  IF strpos(definition,old_lock)=0 OR strpos(definition,custody_refusal)=0 THEN
   RAISE EXCEPTION 'unexpected World reset House guard in %',procedure;
  END IF;
  IF procedure='game_world_reset_publish(uuid,numeric,bytea,text,bytea,bytea,bytea,jsonb,numeric)'::regprocedure THEN
   old_guard := 'game_world_reset_house_catalogue_matches(p_world,p_epoch,p_target,p_map,p_server,p_house_tiles)';
   new_guard := 'game_world_reset_house_matches(p_world,p_epoch,p_target,p_map,p_server,p_client,p_frame,p_house_tiles)';
   definition := replace(replace(definition,old_lock,new_lock),' OR '||custody_refusal,'');
  ELSE
   old_guard := 'game_world_reset_house_catalogue_matches(p_world,p_epoch,p_target,p_map,p_server,j.target_house_tiles)';
   new_guard := 'game_world_reset_house_matches(p_world,p_epoch,p_target,p_map,p_server,p_client,p_frame,j.target_house_tiles)';
   -- Keep historical replay ahead of all current House custody checks.
   old_activation_guard := 'IF NOT COALESCE('||old_guard||$guard$, FALSE) THEN
  RAISE EXCEPTION 'World reset House qualification unavailable' USING ERRCODE='23514';
 END IF;$guard$;
   IF strpos(definition,old_activation_guard)=0 THEN
    RAISE EXCEPTION 'unexpected World reset activation House guard in %',procedure;
   END IF;
   definition := replace(definition,old_activation_guard,'');
   old_guard := 'IF '||custody_refusal||$guard$ THEN
  RAISE EXCEPTION 'World reset House qualification unavailable' USING ERRCODE='23514';
 END IF;$guard$;
   new_guard := 'IF NOT COALESCE('||new_guard||$guard$, FALSE) THEN
  RAISE EXCEPTION 'World reset House qualification unavailable' USING ERRCODE='23514';
 END IF;$guard$;
   definition := replace(definition,old_lock,new_lock);
   IF strpos(definition,new_lock)=0 THEN
    RAISE EXCEPTION 'missing World reset activation House lock in %',procedure;
   END IF;
  END IF;
  IF strpos(definition,old_guard)=0 THEN
   RAISE EXCEPTION 'unexpected World reset House guard in %',procedure;
  END IF;
  definition := replace(definition,old_guard,new_guard);
  IF strpos(definition,custody_refusal)>0 THEN
   RAISE EXCEPTION 'unexpected World reset House custody refusal in %',procedure;
  END IF;
  EXECUTE definition;
 END LOOP;
END $$;

REVOKE ALL ON FUNCTION game_world_reset_publish(UUID,NUMERIC,BYTEA,TEXT,BYTEA,BYTEA,BYTEA,JSONB,NUMERIC) FROM PUBLIC;
REVOKE ALL ON FUNCTION game_world_reset_activate(UUID,NUMERIC,BYTEA,BYTEA,TEXT,BYTEA,BYTEA,BYTEA,UUID,NUMERIC) FROM PUBLIC;
