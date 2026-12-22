-- Content activation registers every authored House as a vacant property without
-- tiles (4242). Its tiles arrive with the first auction. Such a row holds nothing,
-- so it must not refuse a Server Save. Every other House still needs its tiles.
CREATE FUNCTION game_world_reset_held_houses(p_world UUID) RETURNS SETOF TEXT
LANGUAGE sql STABLE AS $$
 SELECT o.house_key FROM game_house_ownership o
 WHERE o.world_id=p_world AND NOT (
  o.owner_character_id IS NULL AND o.owner_guild_id IS NULL
  AND EXISTS(SELECT 1 FROM game_house_properties p
   WHERE (p.world_id,p.house_key)=(o.world_id,o.house_key) AND p.state=1)
  AND NOT EXISTS(SELECT 1 FROM game_house_tiles t
   WHERE (t.world_id,t.house_key)=(o.world_id,o.house_key))
 )
$$;
REVOKE ALL ON FUNCTION game_world_reset_held_houses(UUID) FROM PUBLIC;

DO $$
DECLARE
 procedure REGPROCEDURE;
 definition TEXT;
 old_empty CONSTANT TEXT := 'NOT EXISTS(SELECT 1 FROM game_house_ownership WHERE world_id=p_world)';
 new_empty CONSTANT TEXT := 'NOT EXISTS(SELECT 1 FROM game_world_reset_held_houses(p_world))';
 old_tiles CONSTANT TEXT := 'SELECT 1 FROM game_house_ownership o WHERE o.world_id=p_world
   AND NOT EXISTS(SELECT 1 FROM game_house_tiles t WHERE (t.world_id,t.house_key)=(o.world_id,o.house_key))';
 new_tiles CONSTANT TEXT := 'SELECT 1 FROM game_world_reset_held_houses(p_world) held(house_key)
   WHERE NOT EXISTS(SELECT 1 FROM game_house_tiles t WHERE (t.world_id,t.house_key)=(p_world,held.house_key))';
BEGIN
 EXECUTE format('ALTER FUNCTION game_world_reset_held_houses(UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 -- The installed definitions carry their own search path, owner and ACL.
 FOREACH procedure IN ARRAY ARRAY[
  'game_world_reset_house_qualified(uuid,jsonb,boolean)'::regprocedure,
  'game_world_reset_house_matches(uuid,numeric,bytea,text,bytea,bytea,bytea,jsonb)'::regprocedure
 ] LOOP
  SELECT pg_get_functiondef(procedure) INTO STRICT definition;
  IF strpos(definition,old_empty)=0 THEN
   RAISE EXCEPTION 'unexpected World reset House custody guard in %',procedure;
  END IF;
  definition := replace(definition,old_empty,new_empty);
  IF procedure='game_world_reset_house_qualified(uuid,jsonb,boolean)'::regprocedure THEN
   IF strpos(definition,old_tiles)=0 THEN
    RAISE EXCEPTION 'unexpected World reset House tile guard in %',procedure;
   END IF;
   definition := replace(definition,old_tiles,new_tiles);
  END IF;
  EXECUTE definition;
 END LOOP;
END $$;
