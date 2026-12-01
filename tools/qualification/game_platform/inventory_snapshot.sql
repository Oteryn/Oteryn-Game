-- One read-consistent Game snapshot. No session-local item handles.
WITH RECURSIVE owner AS (
    SELECT character_id, account_id, world_id FROM game_character_roots
    WHERE character_id = :'character'::uuid AND account_id = :'account'::uuid AND world_id = :'world'::uuid
), custody(item_instance_id, world_id, carried, location) AS (
    SELECT s.item_instance_id, s.world_id, true, '{"kind":"backpack_slot"}'::jsonb
    FROM owner JOIN game_item_container_slots s USING (character_id, world_id)
    UNION ALL
    SELECT s.item_instance_id, s.world_id, true, jsonb_build_object('kind', 'equipment', 'slot', s.slot)
    FROM owner JOIN game_character_equipment_slots s USING (character_id, world_id)
    UNION ALL
    SELECT e.item_instance_id, e.world_id, true,
           jsonb_build_object('kind', 'container', 'parent', e.parent_item_instance_id, 'ordinal', e.placement_ordinal)
    FROM owner JOIN game_item_container_entries e USING (character_id, world_id)
    UNION ALL
    SELECT d.item_instance_id, d.world_id, false,
           jsonb_build_object('kind', 'depot', 'town', d.town_id, 'box', d.box_number, 'ordinal', d.ordinal)
    FROM owner JOIN game_item_character_depot_locations d USING (character_id, world_id)
    UNION ALL
    SELECT i.item_instance_id, i.world_id, false, jsonb_build_object('kind', 'inbox', 'ordinal', i.ordinal)
    FROM owner JOIN game_item_character_inbox_locations i USING (character_id, world_id)
), items_at(item_instance_id, world_id, carried, location) AS (
    SELECT * FROM custody
    UNION ALL
    SELECT n.item_instance_id, n.world_id, p.carried,
           jsonb_build_object('kind', 'nested', 'parent', n.parent_item_instance_id, 'ordinal', n.placement_ordinal)
    FROM items_at p JOIN game_item_nested_entries n ON n.parent_item_instance_id = p.item_instance_id
                                                   AND n.world_id = p.world_id
) CYCLE item_instance_id SET cycle USING path,
items AS (
    SELECT l.item_instance_id, l.carried, l.location, l.cycle, i.definition_family,
           i.definition_production_key, i.definition_revision_ref, i.quantity, i.lifecycle
    FROM (SELECT item_instance_id, world_id, carried, location, cycle FROM items_at LIMIT 20001) l LEFT JOIN game_item_instances i USING (item_instance_id, world_id)
), balances AS (
    SELECT 'inventory_gold' AS name, COALESCE(sum(quantity * CASE definition_production_key
        WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100
        WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END)
        FILTER (WHERE carried AND definition_family = 'Item'), 0) AS amount FROM items
    UNION ALL
    SELECT 'gold_pouch', COALESCE(sum(i.quantity * CASE i.definition_production_key
        WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100
        WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END), 0)
    FROM owner JOIN game_item_character_inbox_locations loc USING (character_id, world_id)
    JOIN game_item_instances pouch ON pouch.item_instance_id = loc.item_instance_id
    JOIN game_item_nested_entries n ON n.parent_item_instance_id = pouch.item_instance_id
    JOIN game_item_instances i ON i.item_instance_id = n.item_instance_id
    WHERE pouch.definition_production_key = 'oteryn:item.tibia.i23721' AND i.definition_family = 'Item'
    UNION ALL
    SELECT 'bank_gold', COALESCE((SELECT balance FROM owner JOIN game_account_bank_balances USING (account_id, world_id)), 0)
    UNION ALL
    SELECT 'guild_gold', balance FROM owner JOIN game_guild_members USING (character_id)
                                           JOIN game_guild_bank_balances USING (guild_id)
    UNION ALL
    SELECT 'forge_dust_ledger', balance FROM owner JOIN game_character_forge_dust USING (character_id)
    UNION ALL
    SELECT currency.name, currency.amount FROM owner JOIN game_character_forge_wallets f USING (character_id)
    CROSS JOIN LATERAL (VALUES ('forge_gold', f.gold), ('forge_dust', f.dust),
                               ('forge_slivers', f.slivers), ('forge_cores', f.cores)) AS currency(name, amount)
    UNION ALL
    SELECT 'prey_wildcards', balance FROM owner JOIN game_account_prey_wildcards USING (account_id, world_id)
    UNION ALL
    SELECT 'cosmetic_tokens', balance FROM owner JOIN game_character_cosmetic_tokens USING (character_id, world_id)
    UNION ALL
    SELECT 'bounty_reroll_tokens', balance FROM owner JOIN game_character_bounty_reroll_tokens USING (character_id, world_id)
    UNION ALL
    SELECT 'boss_points', COALESCE(sum(boss_points), 0) FROM owner JOIN game_character_bosstiary_progress USING (character_id)
    UNION ALL
    SELECT track_key, value FROM owner JOIN game_character_quest_tracks USING (character_id)
    WHERE track_key LIKE 'oteryn:taskboard/%'
)
SELECT jsonb_build_object(
    'items', (SELECT COALESCE(jsonb_agg(to_jsonb(items) - 'carried'), '[]') FROM items),
    'balances', (SELECT jsonb_object_agg(name, amount) FROM balances),
    'stash', (SELECT COALESCE(jsonb_object_agg(jsonb_build_array(definition_key, definition_revision)::text, quantity), '{}')
              FROM owner JOIN game_character_stash_balances USING (character_id, world_id) WHERE quantity > 0),
    -- Charm points are derived from the catalogue, earned Bestiary progress and spent unlocks.
    'charm_progress', (SELECT COALESCE(jsonb_object_agg(race_key, kill_count), '{}')
                       FROM owner JOIN game_character_bestiary_progress USING (character_id)),
    'charm_spend', (SELECT COALESCE(jsonb_object_agg(charm_key, unlocked_stage), '{}')
                    FROM owner JOIN game_character_charm_unlocks USING (character_id))
) FROM owner;
