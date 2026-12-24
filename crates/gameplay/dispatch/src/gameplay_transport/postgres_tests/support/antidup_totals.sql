WITH custody AS (
    SELECT item_instance_id FROM game_item_ground_locations
    UNION ALL SELECT item_instance_id FROM game_item_container_slots
    UNION ALL SELECT item_instance_id FROM game_item_container_entries
    UNION ALL SELECT item_instance_id FROM game_item_corpse_container_entries
    UNION ALL SELECT item_instance_id FROM game_item_nested_entries
    UNION ALL SELECT item_instance_id FROM game_item_house_interior_locations
    UNION ALL SELECT item_instance_id FROM game_character_equipment_slots
    UNION ALL SELECT item_instance_id FROM game_item_character_inbox_locations
    UNION ALL SELECT item_instance_id FROM game_item_character_depot_locations
    UNION ALL SELECT item_instance_id FROM game_item_market_escrow_locations
    UNION ALL SELECT item_instance_id FROM game_bazaar_item_locations
    UNION ALL SELECT item_instance_id FROM game_admin_item_confiscations
), duplicates AS (
    SELECT item_instance_id, count(*) AS locations
    FROM custody GROUP BY item_instance_id HAVING count(*) > 1
)
SELECT jsonb_build_object(
    'duplicate_custody', (SELECT jsonb_agg(to_jsonb(d) ORDER BY item_instance_id) FROM duplicates d),
    'items', (SELECT jsonb_agg(
        to_jsonb(i) - ARRAY['state_revision','minted_transaction_id','last_transaction_id']
        ORDER BY item_instance_id
    ) FROM game_item_instances i WHERE lifecycle = 1),
    'bindings', (SELECT jsonb_agg(to_jsonb(t) ORDER BY item_instance_id)
        FROM game_item_bindings t JOIN game_item_instances i USING (item_instance_id)
        WHERE i.lifecycle = 1),
    'tiers', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t))
        FROM game_item_tiers t JOIN game_item_instances i USING (item_instance_id)
        WHERE i.lifecycle = 1),
    'imbuements', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t))
        FROM game_item_imbuements t JOIN game_item_instances i USING (item_instance_id)
        WHERE i.lifecycle = 1),
    'timed_items', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t))
        FROM game_item_timed_states t JOIN game_item_instances i USING (item_instance_id)
        WHERE i.lifecycle = 1),
    'fluids', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t))
        FROM game_item_fluid_states t JOIN game_item_instances i USING (item_instance_id)
        WHERE i.lifecycle = 1),
    'text', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t))
        FROM game_item_texts t JOIN game_item_instances i USING (item_instance_id)
        WHERE i.lifecycle = 1),
    'uncollected_boss_rewards', (SELECT jsonb_agg(to_jsonb(b)
        ORDER BY character_id, world_id, death_id, item_ordinal)
        FROM game_boss_reward_items b WHERE collected_transaction_id IS NULL AND NOT expired),
    'bazaar_gold', (SELECT jsonb_agg(jsonb_build_array(hold_id, buyer_account_id,
        seller_account_id, world_id, amount, incoming_net) ORDER BY hold_id)
        FROM game_bazaar_gold_holds WHERE amount <> 0 OR incoming_net <> 0),
    'stash', (SELECT jsonb_agg(to_jsonb(b) ORDER BY to_jsonb(b))
        FROM game_character_stash_balances b),
    'bank', (SELECT jsonb_agg(to_jsonb(b) - 'last_entry_id' ORDER BY account_id,world_id)
        FROM game_account_bank_balances b WHERE balance <> 0),
    'guild_bank', (SELECT jsonb_agg(to_jsonb(b) ORDER BY to_jsonb(b))
        FROM game_guild_bank_balances b),
    'item_market_gold', (SELECT jsonb_agg(jsonb_build_array(offer_id, account_id,
        escrow_gold, held_credit_gold) ORDER BY offer_id) FROM game_market_offers
        WHERE escrow_gold <> 0 OR held_credit_gold <> 0),
    'coin_market_offer_gold', (SELECT jsonb_agg(jsonb_build_array(offer_id, account_id,
        held_gold) ORDER BY offer_id) FROM game_coin_market_offers WHERE held_gold <> 0),
    'coin_market_operation_gold', (SELECT jsonb_agg(jsonb_build_array(operation_id, account_id,
        held_gold) ORDER BY operation_id) FROM game_coin_operations WHERE held_gold <> 0),
    'prey_cards', (SELECT jsonb_agg(to_jsonb(b) - 'last_claim_id' ORDER BY account_id,world_id)
        FROM game_account_prey_wildcards b WHERE balance <> 0),
    'daily_reward_jokers', (SELECT jsonb_agg(jsonb_build_array(account_id, world_id, jokers)
        ORDER BY account_id, world_id) FROM game_account_daily_reward_jokers WHERE jokers <> 0),
    'forge_dust', (SELECT jsonb_agg(to_jsonb(b) - 'last_entry_id' ORDER BY character_id)
        FROM game_character_forge_dust b WHERE balance <> 0 OR dust_limit <> 100),
    'forge_wallet', (SELECT jsonb_agg(to_jsonb(b) - 'revision' ORDER BY character_id)
        FROM game_character_forge_wallets b),
    'forge_items', (SELECT jsonb_agg(to_jsonb(b) ORDER BY item_instance_id)
        FROM game_character_forge_items b WHERE active),
    'atelier', (SELECT jsonb_agg(jsonb_build_object(
        'character_id', character_id, 'gold', gold,
        'gems', state_json->'gems', 'unrevealed', state_json->'unrevealed',
        'fragments', state_json->'fragments', 'grades', state_json->'grades',
        'fragments_basic', fragments_basic, 'fragments_supreme', fragments_supreme
    ) ORDER BY character_id) FROM game_character_atelier_state),
    'wheel_vessels', (SELECT jsonb_agg(to_jsonb(v) - 'last_wheel_occurrence_id'
        ORDER BY character_id) FROM game_character_wheel_vessels v),
    'bounty_reroll_tokens', (SELECT jsonb_agg(to_jsonb(b) ORDER BY to_jsonb(b))
        FROM game_character_bounty_reroll_tokens b),
    'cosmetic_tokens', (SELECT jsonb_agg(to_jsonb(b) ORDER BY to_jsonb(b))
        FROM game_character_cosmetic_tokens b)
)
