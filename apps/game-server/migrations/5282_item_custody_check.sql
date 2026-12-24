-- Is every item in exactly one place, and does every place belong to somebody?
--
--     SELECT * FROM game_item_custody_findings();
--
-- No row means that each live ItemInstanceId has one location, that a retired one has
-- none, and that every container chain ends at a Character, on the Ground, in a House or
-- in an escrow. It reads one snapshot, locks and writes nothing, and may run beside play.
-- CI and the test server run it after a crash test (DUR-03 section 9, design 7).
--
-- DUPLICATE        a live item in more than one place
-- NO_LOCATION      a live item in no place
-- NO_OWNER         a live item in one place whose container chain ends nowhere
-- RETIRED_LOCATED  a used up item that is still somewhere
--
-- The deferred triggers of game_item_location_exclusive refuse the first, second and
-- fourth at COMMIT. They look at one item, so a chain of containers that closes on
-- itself passes them; NO_OWNER is what finds it. A new location table belongs in both.
-- Rollback: a new migration that drops the function.

CREATE FUNCTION game_item_custody_findings()
RETURNS TABLE(item_instance_id UUID, finding TEXT, lifecycle SMALLINT, quantity BIGINT, locations TEXT[])
LANGUAGE sql STABLE SECURITY DEFINER AS $$
    WITH RECURSIVE located(item, parent, place) AS MATERIALIZED (
        SELECT l.item_instance_id, NULL::uuid, 'ground:' || l.channel_id FROM game_item_ground_locations l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'container slot:' || l.character_id FROM game_item_container_slots l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'equipment:' || l.character_id FROM game_character_equipment_slots l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'inbox:' || l.character_id FROM game_item_character_inbox_locations l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'depot:' || l.character_id FROM game_item_character_depot_locations l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'house:' || l.house_key FROM game_item_house_interior_locations l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'market offer:' || l.offer_id FROM game_item_market_escrow_locations l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'bazaar escrow:' || l.escrow_id FROM game_bazaar_item_locations l
        UNION ALL
        SELECT l.item_instance_id, NULL, 'confiscated:' || l.character_id FROM game_admin_item_confiscations l
        UNION ALL
        SELECT l.item_instance_id, l.parent_item_instance_id, 'backpack:' || l.character_id
          FROM game_item_container_entries l
        UNION ALL
        SELECT l.item_instance_id, l.parent_item_instance_id, 'corpse:' || l.parent_item_instance_id
          FROM game_item_corpse_container_entries l
        UNION ALL
        SELECT l.item_instance_id, l.parent_item_instance_id, 'container:' || l.parent_item_instance_id
          FROM game_item_nested_entries l
    ), owned(item) AS (
        SELECT l.item FROM located l JOIN game_item_instances i ON i.item_instance_id = l.item
         WHERE l.parent IS NULL AND i.lifecycle = 1
        UNION
        SELECT l.item FROM owned o JOIN located l ON l.parent = o.item
          JOIN game_item_instances i ON i.item_instance_id = l.item
         WHERE i.lifecycle = 1
    ), places(item, number, list) AS (
        SELECT l.item, count(*), array_agg(l.place ORDER BY l.place) FROM located l GROUP BY l.item
    )
    SELECT i.item_instance_id,
           CASE WHEN i.lifecycle <> 1 THEN 'RETIRED_LOCATED'
                WHEN p.item IS NULL THEN 'NO_LOCATION'
                WHEN p.number > 1 THEN 'DUPLICATE'
                ELSE 'NO_OWNER' END,
           i.lifecycle, i.quantity::bigint, COALESCE(p.list, '{}'::text[])
      FROM game_item_instances i
      LEFT JOIN places p ON p.item = i.item_instance_id
      LEFT JOIN owned o ON o.item = i.item_instance_id
     WHERE CASE WHEN i.lifecycle = 1 THEN p.number IS DISTINCT FROM 1 OR o.item IS NULL
                ELSE p.item IS NOT NULL END
     ORDER BY i.item_instance_id
$$;

DO $$
BEGIN
    EXECUTE format('ALTER FUNCTION game_item_custody_findings() SET search_path = pg_catalog, %I, pg_temp', current_schema());
END $$;
REVOKE ALL ON FUNCTION game_item_custody_findings() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_item_custody_findings() TO oteryn_game_control;
