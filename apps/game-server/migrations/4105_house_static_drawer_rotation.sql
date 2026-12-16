-- Crystal 201189f8 data/items/items.xml:35424-35427 rotates the map drawer
-- into the wardrobe. Instance-owned containers have a separate admission path.
ALTER FUNCTION game_house_base_decoration_pair(TEXT,TEXT)
 RENAME TO game_house_base_decoration_pair_before_drawer;

CREATE FUNCTION game_house_base_decoration_pair(p_source TEXT,p_target TEXT)
RETURNS BOOLEAN LANGUAGE sql IMMUTABLE AS $$
 SELECT CASE WHEN (p_source,p_target) IN(
  ('oteryn:item.tibia.i9040','oteryn:item.tibia.i9035'),
  ('oteryn:item.tibia.i17358','oteryn:item.tibia.i17356'),
  ('oteryn:item.tibia.i26096','oteryn:item.tibia.i23398'))
  THEN TRUE ELSE game_house_base_decoration_pair_before_drawer(p_source,p_target) END
$$;
DO $$
BEGIN
 EXECUTE format('ALTER FUNCTION game_house_base_decoration_pair(TEXT,TEXT) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_house_base_decoration_pair(TEXT,TEXT) FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_base_decoration_pair(TEXT,TEXT) TO oteryn_game_runtime;

-- The in-place drawer transform keeps the Container's constructed maxSize.
-- Crystal game.cpp:3084-3148 and containers/container.cpp:25-45.
ALTER FUNCTION game_house_decoration_pair(TEXT,TEXT)
 RENAME TO game_house_decoration_pair_before_drawer;
CREATE FUNCTION game_house_decoration_pair(p_source TEXT,p_target TEXT)
RETURNS BOOLEAN LANGUAGE sql IMMUTABLE STRICT AS $$
 SELECT (p_source,p_target) IN(
  ('oteryn:item.tibia.i9040','oteryn:item.tibia.i9035'),
  ('oteryn:item.tibia.i17358','oteryn:item.tibia.i17356'),
  ('oteryn:item.tibia.i26096','oteryn:item.tibia.i23398'))
 OR game_house_decoration_pair_before_drawer(p_source,p_target)
$$;

-- Recover the instance capacity from its immutable, source-fenced rotation receipt.
-- This survives later rotations and uses the existing index on the source instance.
CREATE FUNCTION game_house_drawer_capacity(p_item UUID) RETURNS SMALLINT
LANGUAGE sql STABLE STRICT AS $$
 SELECT 8::smallint
 WHERE EXISTS (
  SELECT 1 FROM game_item_instances i
  JOIN game_item_consume_transform_records r
   ON r.source_item_instance_id=i.item_instance_id AND r.world_id=i.world_id
  WHERE i.item_instance_id=p_item AND i.lifecycle=1 AND i.definition_family='Item'
   AND i.definition_production_key IN('oteryn:item.tibia.i17355','oteryn:item.tibia.i17356')
   AND r.source_kind=5 AND r.recipe='oteryn:house-decoration.native_transform.i17358.v1'
   AND r.before_item->>'definition_production_key'='oteryn:item.tibia.i17358'
   AND r.effects->'house_after'->>'key'='oteryn:item.tibia.i17356'
   AND r.effects->>'house_container_capacity'='8')
$$;

DO $patch$
DECLARE body TEXT; anchor TEXT;
BEGIN
 EXECUTE format('ALTER FUNCTION game_house_decoration_pair(TEXT,TEXT) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_house_drawer_capacity(UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());

 body:=pg_get_functiondef('game_house_decoration_admit(game_item_consume_transform_records)'::regprocedure);
 anchor:='OR game_house_decoration_pair(i.definition_production_key,r.effects->''house_after''->>''key'') IS DISTINCT FROM TRUE';
 IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing House decoration pair proof'; END IF;
 EXECUTE replace(body,anchor,anchor||$capacity$
  OR (i.definition_production_key='oteryn:item.tibia.i17358'
   AND r.effects->'house_after'->>'key'='oteryn:item.tibia.i17356'
   AND (r.effects->>'house_container_capacity' IS DISTINCT FROM '8'
    OR r.recipe IS DISTINCT FROM 'oteryn:house-decoration.native_transform.i17358.v1'
    OR r.source_location->>'custody_kind' IS DISTINCT FROM 'house'))
$capacity$);

 body:=pg_get_functiondef('game_house_container_loop_prepare(UUID,UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA,UUID,UUID,JSONB,BYTEA)'::regprocedure);
 anchor:='cap:=(p_capacities->>replace(root_id::text,''-'',''''))::integer;';
 IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing House root capacity proof'; END IF;
 EXECUTE replace(body,anchor,anchor||$capacity$
  IF cap IS DISTINCT FROM coalesce(game_house_drawer_capacity(root_id),cap) THEN
   RAISE EXCEPTION 'rotated drawer root must retain its original capacity' USING ERRCODE='23514';
  END IF;
$capacity$);

 body:=pg_get_functiondef('game_house_container_line_admit(game_item_loop_move_lines)'::regprocedure);
 anchor:='IF l.to_capacity=0 AND NOT game_house_container_coin_pouch_destination(p,l) THEN';
 IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing House slot capacity proof'; END IF;
 EXECUTE replace(body,anchor,$capacity$
 IF l.to_capacity IS DISTINCT FROM coalesce(game_house_drawer_capacity(l.to_parent_item_instance_id),l.to_capacity) THEN
  RAISE EXCEPTION 'rotated drawer destination must retain its original capacity' USING ERRCODE='23514';
 END IF;
$capacity$||anchor);
END $patch$;
REVOKE ALL ON FUNCTION game_house_decoration_pair(TEXT,TEXT),game_house_drawer_capacity(UUID)
 FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_decoration_pair(TEXT,TEXT),game_house_drawer_capacity(UUID)
 TO oteryn_game_runtime;

-- Read collision releases under the same static House lock as rotation.
-- The movement owner checks the original placement against the current bundle.
CREATE FUNCTION game_house_base_released_solids_fenced(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_bundle BYTEA)
RETURNS SETOF BIGINT LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
 IF octet_length(p_bundle) IS DISTINCT FROM 32 OR NOT game_house_base_decoration_authorize(
  p_session,p_character,p_connection,p_lease,p_scope,p_node,p_node_revision,p_world,p_house) THEN
  RAISE EXCEPTION 'House collision projection requires its current fence' USING ERRCODE='23514';
 END IF;
 PERFORM pg_advisory_xact_lock_shared(hashtextextended('oteryn:house-base:'||p_world::text||':'||p_house,0));
 RETURN QUERY
  SELECT d.placement_key::bigint FROM game_house_base_decorations d
  WHERE d.world_id=p_world AND d.house_key=p_house AND d.bundle_digest=p_bundle
   AND d.definition_key='oteryn:item.tibia.i23398'
  ORDER BY d.placement_key LIMIT 2001;
END $$;
DO $$
BEGIN
 EXECUTE format('ALTER FUNCTION game_house_base_released_solids_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_house_base_released_solids_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA)
 FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_base_released_solids_fenced(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,BYTEA)
 TO oteryn_game_runtime;
