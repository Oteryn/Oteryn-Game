-- The caller proves current recovery and runtime-scope/node custody in the same
-- transaction. Independently verify the active controller for this disclosure.
CREATE FUNCTION game_house_bed_sleep_receipt_read(
    p_current uuid, p_character uuid, p_world uuid, p_generation numeric,
    p_lease numeric, p_scope numeric, p_transport bytea,
    p_original uuid, p_command numeric
) RETURNS bigint
LANGUAGE sql SECURITY DEFINER STABLE
AS $$
    SELECT receipt.slept_at
      FROM game_durability_reconnect_sessions current_session
      JOIN game_character_roots root ON root.character_id=current_session.character_id
      JOIN game_durability_admission_character_guards character_guard
        ON character_guard.character_id=root.character_id
      JOIN game_durability_admission_account_guards account_guard
        ON account_guard.account_id=root.account_id
      JOIN game_durability_reconnect_sessions original_session
        ON original_session.game_session_id=p_original
       AND original_session.character_id=current_session.character_id
       AND original_session.world_id=current_session.world_id
      JOIN game_house_bed_sleep_receipts receipt
        ON receipt.game_session_id=original_session.game_session_id AND receipt.command_id=p_command
     WHERE current_session.game_session_id=p_current AND current_session.character_id=p_character
       AND current_session.world_id=p_world AND current_session.current_generation=p_generation
       AND current_session.character_lease_generation=p_lease
       AND current_session.scope_ownership_generation=p_scope
       AND current_session.session_state=2 AND current_session.current_transport_ref=p_transport
       AND root.lifecycle=1 AND root.account_id=current_session.account_id AND root.world_id=p_world
       AND character_guard.eligible AND character_guard.account_id=root.account_id
       AND character_guard.world_id=p_world AND character_guard.lease_generation=p_lease
       AND character_guard.holder_game_session_id=p_current
       AND account_guard.presence_character_id=p_character AND account_guard.holder_game_session_id=p_current
       AND receipt.binding->>0=p_character::text AND receipt.binding->>1=p_world::text
$$;

REVOKE ALL ON FUNCTION game_house_bed_sleep_receipt_read(uuid,uuid,uuid,numeric,numeric,numeric,bytea,uuid,numeric)
    FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_bed_sleep_receipt_read(uuid,uuid,uuid,numeric,numeric,numeric,bytea,uuid,numeric)
    TO oteryn_game_runtime;
DO $$
BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_house_bed_sleep_receipt_read(uuid,uuid,uuid,numeric,numeric,numeric,bytea,uuid,numeric) SET search_path = pg_catalog, %I, pg_temp',
        current_schema()
    );
END
$$;
