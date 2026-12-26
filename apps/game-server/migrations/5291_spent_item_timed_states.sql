-- 0054 keeps the row and its revision for the lifetime of the instance.
-- Plain-item selectors care only about values still present after a transform.
CREATE VIEW game_item_active_timed_states WITH (security_invoker = true) AS
    SELECT item_instance_id
    FROM game_item_timed_states
    WHERE charges IS NOT NULL OR remaining_ms IS NOT NULL OR deadline_at IS NOT NULL;
REVOKE ALL ON game_item_active_timed_states FROM PUBLIC;
GRANT SELECT ON game_item_active_timed_states TO oteryn_game_runtime, oteryn_game_control;

-- Recreate the installed definitions, including 3893's Rainbow Shield exception
-- in 3690's Market selector and 5227's nested NPC sale proofs. Change only
-- presence tests. Movement capture and deferred comparisons keep the full row.
DO $migration$
DECLARE
    signature TEXT;
    body TEXT;
    original CONSTANT TEXT := 'SELECT 1 FROM game_item_timed_states ';
    replacement CONSTANT TEXT := 'SELECT 1 FROM game_item_active_timed_states ';
    enchanting_guard CONSTANT TEXT := $guard$EXISTS(SELECT 1 FROM game_item_timed_states ts WHERE ts.item_instance_id=i.item_instance_id
     AND (i.definition_production_key NOT IN ('oteryn:item.tibia.i8077','oteryn:item.tibia.i9020')
      OR ts.charges IS NOT NULL OR ts.remaining_ms IS NOT NULL OR ts.deadline_at IS NOT NULL))$guard$;
BEGIN
    FOREACH signature IN ARRAY ARRAY[
        'game_market_stock_candidates(uuid,uuid,integer,text[],text[],uuid,uuid)',
        'game_npc_trade_consistency_guard()',
        'game_item_loop_line_admit()',
        'game_house_container_line_admit(game_item_loop_move_lines)',
        'game_stash_admit()',
        'game_coin_exchange_admit()',
        'game_bazaar_escrows_invalid()',
        'game_item_craft_admit()',
        'game_soul_core_craft_admit(game_item_craft_records)',
        'game_marriage_item_admit()',
        'game_corpse_skinning_admit()',
        'game_forge_operation_admit()',
        'game_forge_available_cores(uuid,uuid)',
        'game_atelier_item_admit()',
        'game_atelier_coin_admit()',
        'game_item_imbuement_item_apply()',
        'game_item_imbuement_admit()',
        'game_quest_callback_admit()'
    ] LOOP
        body := pg_get_functiondef(signature::regprocedure);
        IF strpos(body, original) = 0 THEN
            RAISE EXCEPTION 'missing timed state presence check in %', signature;
        END IF;
        EXECUTE replace(body, original, replacement);
    END LOOP;

    -- 3893 already accepts spent targets, but only for two specific keys.
    -- Keep the recipe and debit checks independent of the timed row.
    body := pg_get_functiondef('game_item_enchanting_admit(game_item_craft_records)'::regprocedure);
    IF strpos(body, enchanting_guard) = 0 THEN
        RAISE EXCEPTION 'missing enchanted gem timed state guard';
    END IF;
    EXECUTE replace(body, enchanting_guard,
        'EXISTS(SELECT 1 FROM game_item_active_timed_states ts WHERE ts.item_instance_id=i.item_instance_id)');
END $migration$;
