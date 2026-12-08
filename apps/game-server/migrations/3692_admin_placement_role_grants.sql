-- The offline placement executor uses the Game control credential.
GRANT EXECUTE ON FUNCTION game_admin_lock_effect_attempt(jsonb,text),
    game_character_lock_placement_policy(numeric,text),
    game_character_placement_has_closed_attempt(uuid,text)
    TO oteryn_game_control;
GRANT INSERT (operation_id,reservation_ref,old_revision,new_revision)
    ON game_character_placement_commits TO oteryn_game_control;
GRANT INSERT ON game_character_channel_transfers, game_character_pending_channel_placements,
    game_character_world_transfers TO oteryn_game_control;
GRANT UPDATE (world_id,character_revision) ON game_character_roots TO oteryn_game_control;

-- The offline executor resolves terminal refusals against the exact registered delivery.
GRANT SELECT ON admin_effect_attempts TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_local_effect(jsonb,text,bigint,text)
    TO oteryn_game_control, oteryn_game_runtime;
