-- Crystal 201189f8 data/items/items.xml:35424-35427 rotates the map drawer
-- into the wardrobe. Instance-owned containers have a separate admission path.
ALTER FUNCTION game_house_base_decoration_pair(TEXT,TEXT)
 RENAME TO game_house_base_decoration_pair_before_drawer;

CREATE FUNCTION game_house_base_decoration_pair(p_source TEXT,p_target TEXT)
RETURNS BOOLEAN LANGUAGE sql IMMUTABLE AS $$
 SELECT CASE WHEN p_source='oteryn:item.tibia.i17358' AND p_target='oteryn:item.tibia.i17356'
  THEN TRUE ELSE game_house_base_decoration_pair_before_drawer(p_source,p_target) END
$$;
DO $$
BEGIN
 EXECUTE format('ALTER FUNCTION game_house_base_decoration_pair(TEXT,TEXT) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_house_base_decoration_pair(TEXT,TEXT) FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_base_decoration_pair(TEXT,TEXT) TO oteryn_game_runtime;
