WITH RECURSIVE nested AS (
    SELECT n.item_instance_id, n.world_id, n.parent_item_instance_id, n.placement_ordinal
    FROM game_item_nested_entries n
    JOIN game_item_container_entries e
      ON (e.item_instance_id, e.world_id) = (n.parent_item_instance_id, n.world_id)
    WHERE e.character_id = encode($1, 'hex')::uuid
    UNION ALL
    SELECT n.item_instance_id, n.world_id, n.parent_item_instance_id, n.placement_ordinal
    FROM game_item_nested_entries n
    JOIN nested p ON (p.item_instance_id, p.world_id) = (n.parent_item_instance_id, n.world_id)
), collateral AS (
    SELECT item_instance_id, world_id, parent_item_instance_id,
           placement_ordinal, 'nested' AS location
    FROM nested
    UNION ALL
    SELECT item_instance_id, world_id, NULL, NULL, 'backpack'
    FROM game_item_container_slots WHERE character_id = encode($1, 'hex')::uuid
    UNION ALL
    SELECT item_instance_id, world_id, NULL, slot, 'equipment'
    FROM game_character_equipment_slots WHERE character_id = encode($1, 'hex')::uuid
)
SELECT jsonb_build_array(c.item_instance_id, c.world_id, c.parent_item_instance_id,
                         c.placement_ordinal, c.location, i.definition_production_key,
                         i.quantity, i.lifecycle)::text
FROM collateral c JOIN game_item_instances i USING (item_instance_id, world_id)
ORDER BY c.item_instance_id;
