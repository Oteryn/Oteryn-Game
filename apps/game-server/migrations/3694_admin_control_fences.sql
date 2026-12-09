-- Admission consumes the committed routing choice only if the destination
-- session is successfully admitted. The later switch trigger still applies
-- ordinary live admission capacity, restrictions and cooldown.
CREATE OR REPLACE FUNCTION game_channel_placement_admit() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE placement record;
BEGIN
    SELECT p.operation_id,t.world_id,t.channel_id INTO placement
    FROM public.game_character_pending_channel_placements p
    JOIN public.game_character_channel_transfers t USING(operation_id)
    WHERE p.character_id=NEW.character_id FOR UPDATE OF p;
    IF FOUND THEN
        IF (NEW.world_id,NEW.channel_id) IS DISTINCT FROM (placement.world_id,placement.channel_id) THEN
            RAISE EXCEPTION 'Admit through the committed Channel' USING ERRCODE='OTH02', DETAIL='TRANSITION';
        END IF;
        DELETE FROM public.game_character_pending_channel_placements WHERE operation_id=placement.operation_id;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_channel_placement_admit() FROM PUBLIC;

-- The control-role commit function rechecks World obligations independently.
DO $migration$
DECLARE
    body text := pg_get_functiondef('game_admin_world_placement_blocked(uuid,uuid,bigint)'::regprocedure);
    anchor constant text := 'SELECT game_character_service_has_house(p_character)';
    patched constant text := anchor || '
    OR EXISTS (SELECT FROM public.game_store_character_service_reservations
                WHERE character_id=p_character AND state=1)';
BEGIN
    IF length(body) - length(replace(body, anchor, '')) <> length(anchor) THEN
        RAISE EXCEPTION 'ADM World placement obligations anchor changed';
    END IF;
    IF position(patched IN body) = 0 THEN
        EXECUTE replace(body, anchor, patched);
    END IF;
END $migration$;

-- An offline refusal for a pending paid service keeps the reservation row
-- share-locked until its transaction seals the receipt.
CREATE OR REPLACE FUNCTION game_admin_lock_pending_character_service(p_character uuid)
RETURNS boolean LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS (SELECT FROM public.game_store_character_service_reservations
                    WHERE character_id=p_character AND state=1 FOR SHARE)
$$;
REVOKE ALL ON FUNCTION game_admin_lock_pending_character_service(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_lock_pending_character_service(uuid)
    TO oteryn_game_runtime, oteryn_game_control;

-- An offline delivery locks its command in the registration order (authority,
-- owner, command) before its attempt, so a later seal needs no further wait.
CREATE OR REPLACE FUNCTION game_admin_lock_offline_effect_command(p_request jsonb)
RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    PERFORM FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    PERFORM FROM public.admin_effect_owners
     WHERE route=COALESCE('world/' || (p_request #>> '{target,world_id}'), 'global') FOR SHARE;
    PERFORM FROM public.admin_effect_commands
     WHERE operation_id=(p_request->>'admin_operation_id')::uuid FOR UPDATE;
END $$;
REVOKE ALL ON FUNCTION game_admin_lock_offline_effect_command(jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_lock_offline_effect_command(jsonb) TO oteryn_game_control;

-- Independently prove capacity and paid-service refusals before sealing the attempt.
CREATE OR REPLACE FUNCTION game_admin_reconcile_offline_refusal(p_request jsonb,p_agent text,p_reason text)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    original record;
    operation text := p_request->>'operation';
    placement jsonb := p_request #> '{params,placement}';
BEGIN
    SELECT a.request_id,a.operation_id,a.state,a.receipt,c.issuer,c.intent_digest,c.route,o.agent_id,o.owner_epoch
      INTO original
      FROM admin_effect_attempts a JOIN admin_effect_commands c USING(operation_id)
      JOIN admin_effect_owners o USING(route)
     WHERE a.request_id=(p_request->>'request_id')::uuid AND a.envelope=p_request
       AND a.agent_id=o.agent_id AND a.owner_epoch=o.owner_epoch AND o.agent_id=p_agent;
    IF NOT FOUND THEN RETURN NULL; END IF;
    IF original.state='no_effect' THEN RETURN original.receipt; END IF;
    IF original.state<>'pending' OR p_reason IS NULL THEN RETURN NULL; END IF;

    -- Serialize the proof with the owner and pending delivery. Expiry is
    -- established by the database; other closures also fence admission.
    PERFORM FROM admin_effect_owners WHERE route=original.route
        AND agent_id=original.agent_id AND owner_epoch=original.owner_epoch FOR SHARE;
    IF NOT FOUND THEN RETURN NULL; END IF;
    PERFORM FROM admin_effect_commands WHERE operation_id=original.operation_id FOR UPDATE;
    IF game_admin_lock_effect_attempt(p_request,original.agent_id)<>'registered' THEN RETURN NULL; END IF;
    LOCK TABLE game_durability_admission_account_guards,game_durability_admission_character_guards,
               game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT;
    IF NOT game_admin_confirm_offline_refusal(p_request,original.issuer,p_reason)
        AND NOT (p_reason='ADM_PRECONDITION_FAILED' AND EXISTS (
            SELECT FROM game_character_roots r
            WHERE r.character_id=(p_request #>> '{target,character_id}')::uuid
              AND r.account_id=(p_request #>> '{target,account_ref}')::uuid
              AND r.world_id=(p_request #>> '{target,world_id}')::uuid
              AND CASE
                  WHEN operation='player.stats.set' OR (
                      operation='character.transfer.placement' AND placement->>'command'='TransferCharacterWorld'
                  ) THEN EXISTS (
                      SELECT FROM game_store_character_service_reservations s
                      WHERE s.character_id=r.character_id AND s.state=1
                  )
                  WHEN operation='character.transfer.placement' AND placement->>'command'='TransferCharacterChannel'
                  THEN r.world_id=(placement->>'world_id')::uuid
                       AND game_channel_full(r.character_id,r.world_id,(placement->>'target_channel_id')::uuid)
                  ELSE false
              END
        ))
    THEN RETURN NULL; END IF;
    RETURN game_admin_resolve_effect_attempt(original.issuer,original.operation_id,original.intent_digest,
        original.request_id,original.agent_id,original.owner_epoch,p_reason,false)->'receipt';
END;
$$;
REVOKE ALL ON FUNCTION game_admin_reconcile_offline_refusal(jsonb,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_offline_refusal(jsonb,text,text) TO oteryn_game_control;

-- The domain outbox retains provenance including the reason reference. Bind its
-- ANL envelope to the exact ADM receipt and the checked authorization decision.
CREATE TABLE IF NOT EXISTS game_adm_g10_anl_outbox (
    event_id uuid PRIMARY KEY REFERENCES game_adm_g10_admin_outbox(event_id),
    request_id uuid NOT NULL UNIQUE REFERENCES admin_effect_authorization_audit(request_id),
    receipt_id uuid NOT NULL UNIQUE REFERENCES admin_command_ledger(ledger_id),
    envelope bytea NOT NULL CHECK (octet_length(envelope) BETWEEN 1 AND 1024)
);
REVOKE ALL ON game_adm_g10_anl_outbox FROM PUBLIC;
GRANT SELECT ON game_adm_g10_anl_outbox TO oteryn_game_control;

CREATE OR REPLACE TRIGGER game_adm_g10_anl_outbox_immutable BEFORE UPDATE OR DELETE
    ON game_adm_g10_anl_outbox FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE OR REPLACE TRIGGER game_adm_g10_anl_outbox_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_anl_outbox EXECUTE FUNCTION game_character_reject_truncate();

CREATE OR REPLACE FUNCTION game_adm_g10_record_anl_event(
    p_request uuid, p_event uuid, p_receipt uuid, p_envelope bytea
) RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    INSERT INTO public.game_adm_g10_anl_outbox(event_id,request_id,receipt_id,envelope)
    SELECT o.event_id,n.request_id,l.ledger_id,p_envelope
    FROM public.admin_node_receipts n
    JOIN public.admin_effect_authorization_audit a USING(request_id,operation_id)
    JOIN public.admin_effect_attempts t USING(request_id,operation_id)
    JOIN public.admin_command_ledger l
        ON l.request_id=n.request_id AND l.admin_operation_id=n.operation_id
    JOIN public.game_adm_g10_admin_outbox o
        ON o.operation_id=n.operation_id AND o.operation=l.operation
    WHERE n.request_id=p_request AND o.event_id=p_event AND l.ledger_id=p_receipt
      AND n.xmin=pg_current_xact_id()::xid AND a.checked_xact=pg_current_xact_id()
      AND o.created_xact_id=pg_current_xact_id()
      AND a.requester=l.admin_id AND t.state='committed' AND t.receipt=n.receipt
      AND n.receipt->>'ledger_id'=p_receipt::text
      AND n.receipt #>> '{result,result,audit_event_id}'=p_event::text
      AND n.receipt->'preview'='null'::jsonb
      AND o.reason_ref=t.envelope #>> '{reason,ticket_ref}';
    RETURN FOUND;
END $$;
REVOKE ALL ON FUNCTION game_adm_g10_record_anl_event(uuid,uuid,uuid,bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_adm_g10_record_anl_event(uuid,uuid,uuid,bytea)
    TO oteryn_game_runtime, oteryn_game_control;
