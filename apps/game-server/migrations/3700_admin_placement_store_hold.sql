-- Keep a pending ADM5 delivery in its source World and seal the refused
-- placement in the existing attempt ledger without consuming its permit.
CREATE OR REPLACE FUNCTION game_admin_lock_world_placement_store_hold(p_character uuid)
RETURNS boolean LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS (
        SELECT FROM game_store_character_service_reservations
        WHERE character_id=p_character AND state=1 FOR SHARE
    )
$$;
REVOKE ALL ON FUNCTION game_admin_lock_world_placement_store_hold(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_lock_world_placement_store_hold(uuid) TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_admin_placement_store_hold_proves_refusal(p_request jsonb)
RETURNS boolean LANGUAGE sql VOLATILE SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT CASE WHEN p_request->>'operation'='character.transfer.placement'
        AND p_request #>> '{params,placement,command}'='TransferCharacterWorld'
    THEN EXISTS (
        SELECT FROM game_character_roots r
        WHERE r.character_id=(p_request #>> '{target,character_id}')::uuid
          AND r.account_id=(p_request #>> '{target,account_ref}')::uuid
          AND r.world_id=(p_request #>> '{target,world_id}')::uuid
          AND r.world_id=(p_request #>> '{params,placement,expected_from_world_id}')::uuid
          AND game_admin_lock_world_placement_store_hold(r.character_id)
    ) ELSE false END
$$;
REVOKE ALL ON FUNCTION game_admin_placement_store_hold_proves_refusal(jsonb) FROM PUBLIC;

-- The exact attempt is locked under its current owner. The command is immutable,
-- so closing this locked row needs no additional command lock.
CREATE OR REPLACE FUNCTION game_admin_seal_placement_store_hold(p_request jsonb,p_agent text)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    sealed jsonb;
BEGIN
    IF game_admin_lock_effect_attempt(p_request,p_agent)<>'registered'
        OR NOT game_admin_placement_store_hold_proves_refusal(p_request)
    THEN RETURN NULL; END IF;

    UPDATE admin_effect_attempts
       SET state='no_effect',
           receipt=jsonb_build_object('ledger_id',gen_random_uuid(),
               'reason','ADM_PRECONDITION_FAILED','closed_at',clock_timestamp())
     WHERE request_id=(p_request->>'request_id')::uuid AND agent_id=p_agent
       AND envelope=p_request AND state='pending'
     RETURNING receipt INTO sealed;
    RETURN sealed;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_seal_placement_store_hold(jsonb,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_seal_placement_store_hold(jsonb,text) TO oteryn_game_control;

-- Amend the two installed functions in place and preserve their other checks.
DO $migration$
DECLARE
    writer text := pg_get_functiondef('game_admin_apply_character_placement(jsonb,text)'::regprocedure);
    verifier text := pg_get_functiondef('game_admin_confirm_offline_refusal(jsonb,text,text)'::regprocedure);
    writer_before text := $old$    IF permit.channel_id IS NULL AND
        game_admin_world_placement_blocked(permit.character_id,permit.from_world_id,now_seconds)
    THEN RETURN false; END IF;$old$;
    writer_after text := $new$    IF permit.channel_id IS NULL THEN
        IF game_character_placement_has_closed_attempt(permit.operation_id,permit.intent_digest)
        THEN RETURN false; END IF;
        IF game_admin_lock_world_placement_store_hold(permit.character_id) THEN
            PERFORM game_admin_seal_placement_store_hold(p_request,p_agent);
            RETURN false;
        END IF;
        IF game_admin_world_placement_blocked(permit.character_id,permit.from_world_id,now_seconds)
        THEN RETURN false; END IF;
    END IF;$new$;
    verifier_before text := $old$    ) OR (op='character.transfer.placement' AND NOT EXISTS (
        SELECT FROM game_character_placement_reservations r
         WHERE r.reservation_ref=(args->>'capacity_reservation_ref')::uuid
           AND r.account_id=target_account AND r.character_id=actor_id AND r.expires_at>clock_timestamp()
    ))
    WHEN 'ADM_RISK_CLASS_MISMATCH' THEN$old$;
    verifier_after text := $new$    ) OR (op='character.transfer.placement' AND NOT EXISTS (
        SELECT FROM game_character_placement_reservations r
         WHERE r.reservation_ref=(args->>'capacity_reservation_ref')::uuid
           AND r.account_id=target_account AND r.character_id=actor_id AND r.expires_at>clock_timestamp()
    ))
    OR game_admin_placement_store_hold_proves_refusal(p_request)
    WHEN 'ADM_RISK_CLASS_MISMATCH' THEN$new$;
BEGIN
    IF position(writer_after IN writer)=0 THEN
        IF length(writer)-length(replace(writer,writer_before,''))<>length(writer_before) THEN
            RAISE EXCEPTION 'ADM World placement writer anchor changed';
        END IF;
        EXECUTE replace(writer,writer_before,writer_after);
    END IF;
    IF position(verifier_after IN verifier)=0 THEN
        IF length(verifier)-length(replace(verifier,verifier_before,''))<>length(verifier_before) THEN
            RAISE EXCEPTION 'ADM placement refusal verifier anchor changed';
        END IF;
        EXECUTE replace(verifier,verifier_before,verifier_after);
    END IF;
END $migration$;
REVOKE ALL ON FUNCTION game_admin_confirm_offline_refusal(jsonb,text,text) FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_apply_character_placement(jsonb,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_apply_character_placement(jsonb,text) TO oteryn_game_control;
