-- The sleep writer owns the receipt table. The gameplay caller only needs
-- to distinguish a replay while holding the existing session lock.
CREATE OR REPLACE FUNCTION game_house_bed_sleep_receipted(p_session UUID, p_command NUMERIC)
RETURNS BOOLEAN
LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_house_bed_sleep_receipts AS r
        WHERE r.game_session_id = p_session AND r.command_id = p_command
    )
$$;


DO $$ BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_house_bed_sleep_receipted(uuid,numeric) SET search_path = pg_catalog, %I, pg_temp',
        current_schema());
END $$;
REVOKE ALL ON FUNCTION game_house_bed_sleep_receipted(UUID, NUMERIC) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_house_bed_sleep_receipted(UUID, NUMERIC) TO oteryn_game_runtime;

-- These identity columns already reject UPDATE via their installed row guards.
-- The column grants let the existing row locks protect the guarded evidence.
GRANT UPDATE (handoff_id) ON game_activity_handoff_participants TO oteryn_game_runtime;
GRANT UPDATE (handoff_id) ON game_activity_runtime_entries TO oteryn_game_runtime;
GRANT UPDATE (handoff_id) ON game_activity_runtime_placements TO oteryn_game_runtime;
GRANT UPDATE (recovery_grant_nonce) ON game_activity_transfer_recoveries TO oteryn_game_runtime;
GRANT UPDATE (character_id) ON game_character_blessings TO oteryn_game_runtime;
GRANT UPDATE (death_occurrence_id) ON game_character_death_receipts TO oteryn_game_runtime;
GRANT UPDATE (character_id) ON game_character_pending_respawns TO oteryn_game_runtime;
GRANT UPDATE (character_id) ON game_character_viola_book_cycles TO oteryn_game_runtime;
GRANT UPDATE (character_id) ON game_item_container_slots TO oteryn_game_runtime;
GRANT UPDATE (handoff_id) ON game_rotten_bak_phase_origins TO oteryn_game_runtime;
