-- Native Store and quest appearances use both published cosmetic namespaces.
-- The fenced Rust owner still admits content and proves the actor owns the display.
ALTER TABLE game_house_podium_displays
 DROP CONSTRAINT game_house_podium_displays_display_key_check,
 DROP CONSTRAINT game_house_podium_displays_check,
 ADD CONSTRAINT game_house_podium_displays_display_key_check
  CHECK(display_key~'^oteryn:((content\.)?outfit|(content\.)?mount|creature)\.[a-z0-9_./-]{1,160}$'),
 ADD CONSTRAINT game_house_podium_displays_check CHECK(display_key~
  CASE display_kind WHEN 1 THEN '^oteryn:(content\.)?outfit\.'
                    WHEN 2 THEN '^oteryn:(content\.)?mount\.'
                    ELSE '^oteryn:creature\.' END);

CREATE OR REPLACE FUNCTION game_house_podium_set(p_world UUID,p_house TEXT,p_item UUID,p_actor UUID,
 p_kind SMALLINT,p_display_kind SMALLINT,p_display_key TEXT,p_variant JSONB,p_expected_revision NUMERIC)
RETURNS NUMERIC LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE a RECORD; i game_item_instances%ROWTYPE; next_revision NUMERIC; guild UUID;
BEGIN
 IF p_world IS NULL OR p_house IS NULL OR p_item IS NULL OR p_actor IS NULL
  OR p_kind IS NULL OR p_kind NOT IN(1,2,3)
  OR p_display_kind IS NULL OR p_display_kind NOT IN(1,2,3)
  OR p_display_key IS NULL OR p_variant IS NULL
  OR jsonb_typeof(p_variant)<>'object' OR octet_length(p_variant::text)>1024
  OR p_display_key!~'^oteryn:((content\.)?outfit|(content\.)?mount|creature)\.[a-z0-9_./-]{1,160}$'
  OR (p_display_kind=1 AND p_display_key!~'^oteryn:(content\.)?outfit\.')
  OR (p_display_kind=2 AND p_display_key!~'^oteryn:(content\.)?mount\.')
  OR (p_display_kind=3 AND p_display_key NOT LIKE 'oteryn:creature.%')
  OR p_expected_revision IS NULL
  OR NOT(p_expected_revision BETWEEN 0 AND 18446744073709551614)
  OR p_expected_revision<>trunc(p_expected_revision) THEN
  RAISE EXCEPTION 'PODIUM_INVALID_INPUT';
 END IF;
 -- Guild mutations lock guild before property. Preserve that order and reject
 -- an ownership change between discovery and the locked property read.
 SELECT owner_guild_id INTO guild FROM game_house_properties WHERE world_id=p_world AND house_key=p_house;
 IF guild IS NOT NULL THEN
  PERFORM 1 FROM game_guilds WHERE guild_id=guild AND world_id=p_world FOR SHARE;
 END IF;
 PERFORM 1 FROM game_house_properties WHERE world_id=p_world AND house_key=p_house FOR UPDATE;
 IF NOT FOUND THEN RAISE EXCEPTION 'PODIUM_NOT_HOUSE_ITEM'; END IF;
 IF (SELECT owner_guild_id FROM game_house_properties WHERE world_id=p_world AND house_key=p_house) IS DISTINCT FROM guild THEN
  RAISE EXCEPTION 'PODIUM_CHANGED';
 END IF;
 SELECT q.*,count(*) OVER() AS grant_count INTO a FROM game_house_access(p_world,p_house,p_actor) q;
 IF NOT FOUND OR a.grant_count<>1 OR a.content_fenced IS DISTINCT FROM false
  OR a.role IS NULL OR a.role NOT IN('OWNER','SUBOWNER') THEN
  RAISE EXCEPTION 'PODIUM_NO_ACCESS';
 END IF;
 SELECT x.* INTO i FROM game_item_instances x JOIN game_item_house_interior_locations h
   ON h.item_instance_id=x.item_instance_id AND h.world_id=x.world_id
  WHERE h.item_instance_id=p_item AND h.world_id=p_world AND h.house_key=p_house FOR UPDATE OF x,h;
 IF NOT FOUND THEN RAISE EXCEPTION 'PODIUM_NOT_HOUSE_ITEM'; END IF;
 IF i.lifecycle<>1 OR i.definition_family<>'Item'
  OR game_house_podium_item_kind(i.definition_production_key) IS DISTINCT FROM p_kind THEN
  RAISE EXCEPTION 'PODIUM_WRONG_ITEM';
 END IF;
 IF (p_kind=1)<>(p_display_kind IN (1,2)) THEN RAISE EXCEPTION 'PODIUM_WRONG_DISPLAY'; END IF;
 SELECT revision INTO next_revision FROM game_house_podium_displays WHERE item_instance_id=p_item FOR UPDATE;
 IF coalesce(next_revision,0)<>p_expected_revision THEN RAISE EXCEPTION 'PODIUM_CHANGED'; END IF;
 next_revision:=coalesce(next_revision,0)+1;
 INSERT INTO game_house_podium_displays(item_instance_id,world_id,house_key,podium_kind,display_kind,
   display_key,display_variant,revision,updated_by,updated_at)
 VALUES(p_item,p_world,p_house,p_kind,p_display_kind,p_display_key,p_variant,next_revision,p_actor,
   floor(extract(epoch FROM clock_timestamp())*1000)::bigint)
 ON CONFLICT(item_instance_id) DO UPDATE SET world_id=excluded.world_id,house_key=excluded.house_key,
   podium_kind=excluded.podium_kind,display_kind=excluded.display_kind,
   display_key=excluded.display_key,display_variant=excluded.display_variant,revision=excluded.revision,
   updated_by=excluded.updated_by,updated_at=excluded.updated_at;
 RETURN next_revision;
END $$;

DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_house_podium_set(UUID,TEXT,UUID,UUID,SMALLINT,SMALLINT,TEXT,JSONB,NUMERIC) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_house_podium_set(UUID,TEXT,UUID,UUID,SMALLINT,SMALLINT,TEXT,JSONB,NUMERIC)
 FROM PUBLIC,oteryn_game_runtime,oteryn_game_control;
