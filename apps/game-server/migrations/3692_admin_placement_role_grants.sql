-- The offline placement executor uses the Game control credential.
GRANT EXECUTE ON FUNCTION game_admin_lock_effect_attempt(jsonb,text),
    game_character_lock_placement_policy(numeric,text),
    game_character_placement_has_closed_attempt(uuid,text)
    TO oteryn_game_control;
REVOKE INSERT ON game_character_placement_reservations FROM oteryn_game_control;

-- Row locks do not convey authority to rewrite the locked rows.
CREATE OR REPLACE FUNCTION game_admin_lock_character_account(p_account uuid,p_weak boolean)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF p_weak THEN
        PERFORM 1 FROM game_character_account_guards WHERE account_id=p_account FOR NO KEY UPDATE NOWAIT;
    ELSE
        PERFORM 1 FROM game_character_account_guards WHERE account_id=p_account FOR UPDATE NOWAIT;
    END IF;
    RETURN FOUND;
END;
$$;
CREATE OR REPLACE FUNCTION game_admin_lock_character_recovery_admission()
RETURNS SETOF game_character_recovery_admissions
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT * FROM game_character_recovery_admissions ORDER BY recovery_generation DESC LIMIT 1 FOR SHARE
$$;
CREATE OR REPLACE FUNCTION game_admin_lock_character_root(p_character uuid)
RETURNS SETOF game_character_roots
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT * FROM game_character_roots WHERE character_id=p_character FOR UPDATE
$$;
CREATE OR REPLACE FUNCTION game_admin_lock_account_security_floor(p_subject text)
RETURNS TABLE(source_authority text, operation text, source_revision text, decision_identity text,
              observed_at bigint, semantic_facts bytea)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    WITH source AS MATERIALIZED (
        SELECT source_authority FROM game_durability_native_source_registration WHERE registration_id=1 FOR SHARE
    )
    SELECT f.source_authority,f.operation,f.source_revision::text,f.decision_identity,f.observed_at,f.semantic_facts
      FROM game_durability_native_source_floors f JOIN source s USING (source_authority)
     WHERE f.registration_id=1 AND f.floor_subject=p_subject FOR SHARE OF f
$$;
REVOKE ALL ON FUNCTION game_admin_lock_character_account(uuid,boolean),
    game_admin_lock_character_recovery_admission(), game_admin_lock_character_root(uuid),
    game_admin_lock_account_security_floor(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_lock_character_account(uuid,boolean),
    game_admin_lock_character_recovery_admission(), game_admin_lock_character_root(uuid),
    game_admin_lock_account_security_floor(text) TO oteryn_game_control, oteryn_game_runtime;

-- Preview and execution authorize, journal and retain the exact CLI delivery.
GRANT EXECUTE ON FUNCTION game_admin_authorize_effect(jsonb,jsonb,boolean),
    game_admin_store_effect_preview(jsonb,text,jsonb),
    game_admin_session_assignment_key(uuid,uuid,text,uuid),
    game_runtime_scope_assignment_observation_valid(bytea) TO oteryn_game_control;

-- Root updates evaluate the name expressions and the deferred progression checks.
GRANT EXECUTE ON FUNCTION game_character_is_name(text), game_character_name_key(text),
    game_character_wheel_consistency(uuid) TO oteryn_game_control;
GRANT SELECT ON game_character_hazard_revision_chain_rotten_blood_arena,
    game_character_hazard_revision_chain_rotten_blood, game_character_hazard_revision_chain_soul_war,
    game_character_hazard_revision_chain_primal, game_character_hazard_revision_chain,
    game_character_atelier_revision_chain TO oteryn_game_control;
GRANT SELECT (character_id,original_character_revision,committed_character_revision,level_before,
    level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,
    simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision)
    ON game_character_atelier_receipts, game_character_hazard_receipts, game_character_prey_receipts,
    game_character_primal_hazard_receipts, game_character_rotten_blood_receipts,
    game_character_soul_war_receipts TO oteryn_game_control;

-- World placement reads transfer obligations and the admission and native-source fences.
GRANT SELECT (character_id) ON game_character_pending_arrivals, game_character_prey_expansions
    TO oteryn_game_control;
GRANT SELECT (character_id,slot_account_id,purchase_id) ON game_prey_expansion_purchases
    TO oteryn_game_control;
GRANT SELECT (character_id,session_state) ON game_durability_reconnect_sessions TO oteryn_game_control;
GRANT SELECT (account_id,presence_character_id) ON game_durability_admission_account_guards
    TO oteryn_game_control;
GRANT SELECT ON game_durability_admission_character_guards TO oteryn_game_control;

-- Only the offline CLI resolves terminal refusals on this path.
GRANT EXECUTE ON FUNCTION game_admin_reconcile_local_effect(jsonb,text,bigint,text)
    TO oteryn_game_control;

ALTER FUNCTION game_admin_item_delivery_context(jsonb,text,text,text) SECURITY DEFINER;
ALTER FUNCTION game_admin_compensation_inbox_snapshot(uuid,uuid,uuid) SECURITY DEFINER;
GRANT EXECUTE ON FUNCTION game_admin_item_delivery_context(jsonb,text,text,text),
    game_admin_compensation_inbox_snapshot(uuid,uuid,uuid),
    game_admin_compensation_definition_current(uuid,bytea),
    game_admin_compensation_inbox_revision(uuid,uuid,uuid,numeric,numeric,bigint,numeric)
    TO oteryn_game_control, oteryn_game_runtime;
GRANT SELECT (loss_id,source_item_id,account_id,character_id,world_id,revision,remaining,
    definition_key,definition_revision,content_digest) ON game_admin_item_losses TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_admin_lock_confiscation_items(p_character uuid,p_world uuid)
RETURNS SETOF uuid LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT i.item_instance_id FROM game_item_instances i
     WHERE i.item_instance_id IN (
        SELECT b.item_instance_id FROM game_item_container_slots b
         WHERE b.character_id=p_character AND b.world_id=p_world
        UNION ALL
        SELECT e.item_instance_id FROM game_item_container_slots b
        JOIN game_item_container_entries e ON e.parent_item_instance_id=b.item_instance_id
             AND e.character_id=b.character_id AND e.world_id=b.world_id
         WHERE b.character_id=p_character AND b.world_id=p_world
     ) ORDER BY i.item_instance_id LIMIT 258 FOR UPDATE OF i
$$;
REVOKE ALL ON FUNCTION game_admin_lock_confiscation_items(uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_lock_confiscation_items(uuid,uuid)
    TO oteryn_game_control, oteryn_game_runtime;

-- Keep the item mutation behind the exact registered and authorized delivery.
-- The raw owner functions and item write tables remain private.
CREATE OR REPLACE FUNCTION game_admin_apply_offline_item_effect(
    p_request jsonb, p_agent text, p_lease numeric, p_parent uuid, p_placement uuid
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    op text := p_request->>'operation';
    required_permission text := CASE op
        WHEN 'character.item.confiscate' THEN 'game.player.item.confiscate'
        WHEN 'character.item.compensate' THEN 'game.player.item.compensate' END;
    args jsonb := p_request->'params';
    subject jsonb := p_request->'target';
    delivery_operation uuid := (p_request->>'admin_operation_id')::uuid;
    issuer text;
    intent text;
BEGIN
    IF required_permission IS NOT NULL AND p_request->>'dry_run' = 'false'
        AND p_request->>'operation_version' = '1'
        AND p_request #>> '{actor,permission}' = required_permission
        AND nullif(btrim(p_request #>> '{reason,ticket_ref}'),'') IS NOT NULL
        AND (p_request #>> '{actor,step_up_at}')::timestamptz
            BETWEEN clock_timestamp()-interval '5 minutes' AND (p_request->>'issued_at')::timestamptz
        AND (op <> 'character.item.confiscate' OR p_request->>'risk_class' = 'R4')
        AND game_admin_lock_effect_attempt(p_request,p_agent) = 'registered'
    THEN
        SELECT c.issuer,c.intent_digest INTO issuer,intent
        FROM admin_effect_commands c JOIN admin_effect_attempts a USING (operation_id)
        JOIN admin_effect_authorization_audit auth USING (operation_id,request_id)
        JOIN admin_effect_authority current_authority
          ON current_authority.singleton AND current_authority.revision=auth.authority_revision
        WHERE c.operation_id=delivery_operation AND a.request_id=(p_request->>'request_id')::uuid
          AND auth.checked_xact=pg_current_xact_id() AND auth.permission=required_permission
          AND auth.expires_at=(p_request->>'expires_at')::timestamptz
          AND auth.requester=p_request #>> '{actor,admin_id}' AND auth.targets=jsonb_build_array(subject)
          AND NOT EXISTS (
              SELECT FROM unnest(ARRAY[auth.requester,auth.approver]) principals(admin_id)
               WHERE principals.admin_id IS NOT NULL AND NOT EXISTS (
                   SELECT FROM jsonb_array_elements(current_authority.grants) grants(value)
                    WHERE grants.value=jsonb_build_object(
                        'operation',op,'version',p_request->'operation_version',
                        'permission',required_permission,'target',subject,'admin_id',principals.admin_id)
               )
          )
          AND (p_request->>'risk_class' <> 'R4' OR (
               auth.approver=p_request #>> '{approvals,0,admin_id}'
               AND auth.approval_id=p_request #>> '{approvals,0,approval_id}'
               AND auth.approval_revision=game_admin_current_effect_approval(p_request,auth.authority_revision)
          ))
          AND EXISTS (
              SELECT FROM admin_effect_previews p JOIN admin_effect_attempts preview USING (request_id)
              JOIN admin_effect_commands pc ON pc.operation_id=preview.operation_id
               WHERE p.preview_digest=args->>'preview_digest' AND p.valid_until>clock_timestamp()
                 AND preview.state='committed' AND pc.issuer=c.issuer
                 AND preview.envelope->>'dry_run'='true'
                 AND preview.envelope->'operation'=p_request->'operation'
                 AND preview.envelope->'operation_version'=p_request->'operation_version'
                 AND preview.envelope->'risk_class'=p_request->'risk_class'
                 AND preview.envelope #> '{actor,admin_id}'=p_request #> '{actor,admin_id}'
                 AND preview.envelope #> '{actor,permission}'=p_request #> '{actor,permission}'
                 AND preview.envelope->'reason'=p_request->'reason'
                 AND preview.envelope->'target'=subject
                 AND (preview.envelope->'params')-'preview_digest'=args-'preview_digest'
          );
    END IF;
    IF issuer IS NULL THEN
        RETURN CASE op WHEN 'character.item.confiscate' THEN to_jsonb('ADM_FORBIDDEN'::text)
                       ELSE jsonb_build_object('error','ADM_FORBIDDEN') END;
    END IF;
    IF op = 'character.item.confiscate' THEN
        RETURN to_jsonb(game_admin_item_confiscate_effect(
            issuer,delivery_operation,intent,(args->>'line_id')::uuid,
            (subject->>'account_ref')::uuid,(subject->>'character_id')::uuid,(subject->>'world_id')::uuid,
            p_lease,(args->>'item_instance_id')::uuid,p_parent,p_placement,
            (args->>'expected_custody_revision')::numeric,(args->>'quantity')::bigint,
            args->>'item_definition_key',args->>'definition_revision',(args->>'provenance_ref')::uuid,
            (p_request->>'expires_at')::timestamptz));
    END IF;
    RETURN game_admin_item_compensate_effect(
        issuer,delivery_operation,intent,(args->>'line_id')::uuid,
        (subject->>'account_ref')::uuid,(subject->>'character_id')::uuid,(subject->>'world_id')::uuid,
        p_lease,(args->>'loss_id')::uuid,(args->>'expected_loss_revision')::bigint,
        args->>'expected_inventory_revision',(args->>'quantity')::bigint,p_request->>'risk_class',
        args->>'item_definition_key',args->>'definition_revision',(args->>'provenance_ref')::uuid,
        (p_request->>'expires_at')::timestamptz);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_apply_offline_item_effect(jsonb,text,numeric,uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_apply_offline_item_effect(jsonb,text,numeric,uuid,uuid)
    TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_admin_apply_runtime_item_effect(jsonb,text,numeric,uuid,uuid)
RETURNS jsonb LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT game_admin_apply_offline_item_effect($1,$2,$3,$4,$5)
$$;
CREATE OR REPLACE FUNCTION game_admin_dispatch_item_effect(jsonb,text,numeric,uuid,uuid)
RETURNS jsonb LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF has_function_privilege(current_user,'game_admin_apply_offline_item_effect(jsonb,text,numeric,uuid,uuid)','EXECUTE')
    THEN RETURN game_admin_apply_offline_item_effect($1,$2,$3,$4,$5); END IF;
    RETURN game_admin_apply_runtime_item_effect($1,$2,$3,$4,$5);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_apply_runtime_item_effect(jsonb,text,numeric,uuid,uuid),
    game_admin_dispatch_item_effect(jsonb,text,numeric,uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_apply_runtime_item_effect(jsonb,text,numeric,uuid,uuid)
    TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_admin_dispatch_item_effect(jsonb,text,numeric,uuid,uuid)
    TO oteryn_game_control,oteryn_game_runtime;

-- Resolve only a pending delivery whose exact authorization was checked in
-- this transaction. Functions using this predicate still check domain proof.
CREATE OR REPLACE FUNCTION game_admin_offline_authorized(p_request jsonb,p_agent text)
RETURNS boolean LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF game_admin_lock_effect_attempt(p_request,p_agent) <> 'registered' THEN
        RETURN false;
    END IF;
    RETURN EXISTS (
        SELECT FROM admin_effect_authorization_audit a JOIN admin_effect_authority h
          ON h.singleton AND h.revision=a.authority_revision
         WHERE a.request_id=(p_request->>'request_id')::uuid
           AND a.operation_id=(p_request->>'admin_operation_id')::uuid
           AND a.checked_xact=pg_current_xact_id()
           AND a.requester=p_request #>> '{actor,admin_id}'
           AND a.permission=p_request #>> '{actor,permission}'
           AND a.expires_at=(p_request->>'expires_at')::timestamptz
           AND clock_timestamp()<a.expires_at
           AND (p_request->>'risk_class'<>'R4' OR p_request->>'dry_run'='true'
               OR (a.approver=p_request #>> '{approvals,0,admin_id}'
                   AND a.approval_id=p_request #>> '{approvals,0,approval_id}'
                   AND a.approval_revision=game_admin_current_effect_approval(p_request,a.authority_revision)))
    );
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_authorized(jsonb,text) FROM PUBLIC;

-- Build the successor from the locked mirrors and retained history. The
-- operator supplies neither lease state nor encoded publication evidence.
CREATE OR REPLACE FUNCTION game_admin_rebind_placed_character(p_move game_character_placement_reservations,p_now bigint)
RETURNS void LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    guard game_durability_admission_character_guards;
    character_key_bytes bytea := decode('02','hex') || uuid_send(p_move.character_id);
    old_wire bytea;
    old_state bytea;
    source_head bytea;
    observed bigint;
    decision text;
    payload text;
BEGIN
    SELECT * INTO guard FROM game_durability_admission_character_guards
    WHERE character_id=p_move.character_id FOR UPDATE;
    IF NOT FOUND THEN RETURN; END IF;
    IF guard.account_id<>p_move.account_id OR guard.world_id<>p_move.from_world_id
        OR guard.holder_game_session_id IS NOT NULL
        OR guard.source_authority<>'game:wp5-fresh-admission-composition'
        OR NOT EXISTS (
            SELECT FROM game_durability_admission_guard_history h
             WHERE h.guard_key=character_key_bytes
               AND h.publication_revision=guard.publication_revision
               AND h.source_authority=guard.source_authority AND h.source_revision=guard.source_revision
               AND h.decision_identity=guard.decision_identity AND h.change_json=guard.change_json
        ) THEN
        RAISE EXCEPTION 'Placement requires the exact offline admission guard' USING ERRCODE='23514';
    END IF;
    old_wire := game_admin_offline_wire_payload(guard.change_json);
    source_head := character_key_bytes || game_admin_offline_wire_text(guard.source_authority) || decode('02','hex')
        || game_admin_offline_wire_u64(guard.source_revision)
        || game_admin_offline_wire_text(guard.decision_identity) || int8send(guard.source_observed_at)
        || game_admin_offline_wire_u64(guard.clock_uncertainty_seconds);
    old_state := game_admin_offline_wire_u64(guard.publication_revision) || decode('02','hex')
        || game_admin_offline_wire_text(guard.account_id::text) || uuid_send(guard.world_id)
        || boolsend(guard.eligible) || game_admin_offline_wire_u64(guard.lease_generation) || decode('00','hex');
    IF substring(old_wire FOR length(source_head)) IS DISTINCT FROM source_head
        OR substring(old_wire FROM length(old_wire)-length(old_state)+1) IS DISTINCT FROM old_state
        OR length(old_wire)-length(source_head)-length(old_state) NOT IN (2,9,10) THEN
        RAISE EXCEPTION 'Placement cannot rebind a mismatched admission payload' USING ERRCODE='23514';
    END IF;
    observed := greatest(p_now,guard.source_observed_at);
    decision := 'world-transfer:' || (guard.source_revision+1)::text;
    payload := game_admin_offline_wire_envelope(
        character_key_bytes || game_admin_offline_wire_text(guard.source_authority) || decode('02','hex')
        || game_admin_offline_wire_u64(guard.source_revision+1) || game_admin_offline_wire_text(decision)
        || int8send(observed) || int8send(0) || decode('02','hex')
        || game_admin_offline_wire_u64(guard.publication_revision)
        || game_admin_offline_wire_u64(guard.publication_revision+1) || decode('02','hex')
        || game_admin_offline_wire_text(guard.account_id::text) || uuid_send(p_move.world_id)
        || boolsend(guard.eligible) || game_admin_offline_wire_u64(guard.lease_generation+1) || decode('00','hex'));
    UPDATE game_durability_admission_character_guards SET world_id=p_move.world_id,
        lease_generation=guard.lease_generation+1,publication_revision=guard.publication_revision+1,
        source_revision=guard.source_revision+1,decision_identity=decision,source_observed_at=observed,
        clock_uncertainty_seconds=0,change_json=payload WHERE character_id=p_move.character_id;
    INSERT INTO game_durability_admission_guard_history
        (guard_key,publication_revision,source_authority,source_revision,decision_identity,change_json)
    VALUES (character_key_bytes,guard.publication_revision+1,guard.source_authority,guard.source_revision+1,decision,payload);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_rebind_placed_character(game_character_placement_reservations,bigint)
    FROM PUBLIC;

CREATE OR REPLACE FUNCTION game_admin_world_placement_blocked(p_character uuid,p_from uuid,p_now bigint)
RETURNS boolean LANGUAGE sql STABLE SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT game_character_service_has_house(p_character)
    OR EXISTS (SELECT FROM game_house_properties WHERE owner_character_id=p_character)
    OR EXISTS (SELECT FROM game_house_bids WHERE character_id=p_character AND state=1)
    OR EXISTS (SELECT 1 FROM game_guild_members WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_account_guild_leadership WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_market_offers WHERE world_id=p_from AND character_id=p_character AND (state=1 OR held_credit_gold>0))
             OR EXISTS (SELECT 1 FROM game_coin_market_offers WHERE character_id=p_character AND state IN (0,1,2))
             OR EXISTS (SELECT 1 FROM game_item_container_slots WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_character_equipment_slots WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_item_character_depot_locations WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_item_character_inbox_locations WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_character_stash_balances WHERE character_id=p_character AND quantity>0)
             OR EXISTS (
                 SELECT 1 FROM game_prey_expansion_purchases p WHERE p.character_id=p_character
                 AND CASE WHEN p.slot_account_id IS NULL THEN NOT EXISTS (
                     SELECT 1 FROM game_character_prey_expansions e WHERE e.character_id=p.character_id
                 ) ELSE NOT EXISTS (
                     SELECT 1 FROM store_delivery_receipts r
                     WHERE r.purchase_request_id=p.purchase_id AND r.character_id=p.character_id
                       AND r.entitlement_key='permanent-prey-slot'
                 ) END
             )
             OR EXISTS (
                 SELECT 1 FROM game_charm_expansion_purchases p WHERE p.character_id=p_character
                 AND NOT EXISTS (
                     SELECT 1 FROM store_delivery_receipts r
                     WHERE r.purchase_request_id=p.purchase_id AND r.character_id=p.character_id
                       AND r.entitlement_key='charm-expansion'
                 )
             )
             OR EXISTS (
                 SELECT 1 FROM game_bazaar_escrows WHERE seller_character_id=p_character
                   AND world_id=p_from AND state IN ('ESCROWED','INVALID')
             )
             OR EXISTS (SELECT 1 FROM game_character_pending_channel_placements WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_character_pending_arrivals WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_character_pending_respawns WHERE character_id=p_character)
             OR EXISTS (SELECT 1 FROM game_mail_operations m JOIN game_mail_outbox o USING(mail_id)
                        WHERE (m.sender_character_id=p_character OR m.recipient_character_id=p_character) AND o.published_at IS NULL)
    OR coalesce((SELECT to_timestamp(p_now) AT TIME ZONE 'UTC'
                    < (to_timestamp(occurred_at) AT TIME ZONE 'UTC')+interval '6 months'
                   FROM game_character_world_transfers WHERE character_id=p_character
                  ORDER BY new_revision DESC LIMIT 1),false)
$$;
REVOKE ALL ON FUNCTION game_admin_world_placement_blocked(uuid,uuid,bigint) FROM PUBLIC;

CREATE OR REPLACE FUNCTION game_admin_apply_character_placement(p_request jsonb,p_agent text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    args jsonb := p_request->'params';
    detail jsonb := args->'placement';
    permit game_character_placement_reservations;
    root game_character_roots;
    approved jsonb;
    destination record;
    now_seconds bigint := floor(extract(epoch FROM clock_timestamp()))::bigint;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'character.transfer.placement'
        OR p_request->>'dry_run' IS DISTINCT FROM 'false' OR p_request->>'risk_class' IS DISTINCT FROM 'R4'
        OR NOT game_admin_offline_authorized(p_request,p_agent) THEN RETURN false; END IF;
    LOCK TABLE game_durability_admission_account_guards,game_durability_admission_character_guards,
               game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT;
    SELECT r.* INTO permit FROM game_character_placement_reservations r
    JOIN admin_effect_commands c ON c.operation_id=r.operation_id
    WHERE r.reservation_ref=(args->>'capacity_reservation_ref')::uuid
        AND r.operation_id=(p_request->>'admin_operation_id')::uuid
        AND r.operation_id=(args->>'transfer_operation_id')::uuid
        AND c.intent_digest=game_character_placement_command_digest(r.intent_digest,args->>'preview_digest')
        AND r.account_id=(args->>'account_id')::uuid AND r.character_id=(args->>'character_id')::uuid
        AND r.from_world_id=(p_request #>> '{target,world_id}')::uuid
        AND r.account_id=(p_request #>> '{target,account_ref}')::uuid
        AND r.character_id=(p_request #>> '{target,character_id}')::uuid
        AND r.from_world_id=coalesce((detail->>'expected_from_world_id')::uuid,(detail->>'world_id')::uuid)
        AND r.world_id=coalesce((detail->>'target_world_id')::uuid,(detail->>'world_id')::uuid)
        AND r.from_channel_id IS NOT DISTINCT FROM (detail->>'expected_from_channel_id')::uuid
        AND r.channel_id IS NOT DISTINCT FROM (detail->>'target_channel_id')::uuid
        AND r.policy_revision=(args->>'transfer_policy_revision')::numeric
        AND r.recovery_generation=(SELECT recovery_generation FROM game_admin_lock_character_recovery_admission())
        AND r.expires_at>clock_timestamp()
        AND game_character_lock_placement_policy(r.policy_revision,args #>> '{authorization,profile}');
    IF NOT FOUND THEN RETURN false; END IF;

    PERFORM game_admin_lock_character_account(permit.account_id,false);
    SELECT * INTO root FROM game_admin_lock_character_root(permit.character_id);
    IF NOT FOUND OR root.account_id<>permit.account_id OR root.world_id<>permit.from_world_id
        OR root.lifecycle<>1 OR root.character_revision<>(args->>'expected_character_revision')::numeric
        OR root.character_revision<>(args->>'expected_lifecycle_revision')::numeric
        OR EXISTS (SELECT FROM game_durability_reconnect_sessions s
                    WHERE s.character_id=permit.character_id AND s.session_state IN (1,2))
        OR EXISTS (SELECT FROM game_durability_admission_character_guards g
                    WHERE g.character_id=permit.character_id AND g.holder_game_session_id IS NOT NULL)
        OR game_account_closure_closed(permit.account_id)
        OR NOT EXISTS (
            SELECT FROM game_runtime_scope_assignments a
            JOIN game_durability_admission_runtime_guards g USING(scope_key,ownership_generation)
             WHERE a.scope_kind=1 AND a.world_id=permit.world_id AND a.state=1 AND g.ready
               AND (permit.channel_id IS NULL OR a.channel_id=permit.channel_id)
               AND game_runtime_scope_assignment_observation_valid(a.scope_key)
               AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision)
        ) THEN RETURN false; END IF;

    SELECT p.preview->'impact' INTO approved
      FROM admin_effect_previews p JOIN admin_effect_attempts d USING(request_id)
     WHERE p.preview_digest=args->>'preview_digest' AND p.valid_until>clock_timestamp()
       AND d.state='committed' AND d.envelope->>'dry_run'='true'
       AND d.envelope->'operation'=p_request->'operation' AND d.envelope->'target'=p_request->'target'
       AND d.envelope #>> '{actor,admin_id}'=p_request #>> '{actor,admin_id}'
       AND (d.envelope->'params')-'preview_digest'=args-'preview_digest';
    IF NOT FOUND OR approved #>> '{result,character_revision}' IS DISTINCT FROM (root.character_revision+1)::text
        OR approved->>'character_lease_generation' IS DISTINCT FROM (
            SELECT lease_generation::text FROM game_durability_admission_character_guards
             WHERE character_id=permit.character_id)
        OR NOT EXISTS (
            SELECT FROM game_runtime_scope_assignments a JOIN game_durability_admission_runtime_guards g
             USING(scope_key,ownership_generation)
             WHERE a.world_id=permit.from_world_id AND a.scope_kind=1 AND a.state=1 AND g.ready
               AND (permit.from_channel_id IS NULL OR a.channel_id=permit.from_channel_id)
               AND a.ownership_generation::text=approved->>'source_ownership_generation'
               AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision)
        )
    THEN RETURN false; END IF;
    SELECT * INTO destination FROM game_admin_lock_ready_channel(permit.world_id,permit.channel_id,true);
    IF NOT FOUND OR approved->>'destination_fence' IS DISTINCT FROM rtrim(translate(
        encode(sha256(convert_to(format('["%s","%s","%s","%s"]',destination.channel_id,
            destination.ownership_generation,destination.holder_registration_revision,
            destination.publication_revision),'UTF8')),'base64'),'+/','-_'),'=')
    THEN RETURN false; END IF;
    IF permit.channel_id IS NULL AND
        game_admin_world_placement_blocked(permit.character_id,permit.from_world_id,now_seconds)
    THEN RETURN false; END IF;

    IF permit.channel_id IS NOT NULL AND (
        NOT EXISTS (SELECT FROM game_channel_switch_status(permit.character_id,permit.world_id) s
                     WHERE s.last_channel_id=permit.from_channel_id AND s.cooldown_left_ms=0)
        OR NOT EXISTS (SELECT FROM game_channel_pvp_types
                         WHERE world_id=permit.world_id AND channel_id=permit.channel_id)
        OR game_channel_full(permit.character_id,permit.world_id,permit.channel_id)
        OR game_channel_switch_lock(permit.character_id,permit.world_id,permit.channel_id) IS NOT NULL
    ) THEN RETURN false; END IF;
    INSERT INTO game_character_placement_commits(operation_id,reservation_ref,old_revision,new_revision)
    VALUES(permit.operation_id,permit.reservation_ref,root.character_revision,root.character_revision+1);
    IF permit.channel_id IS NOT NULL THEN
        INSERT INTO game_character_channel_transfers
            (character_id,operation_id,old_revision,new_revision,world_id,from_channel_id,channel_id,
             occurred_at,purpose,old_name,new_name,old_lifecycle,new_lifecycle)
        VALUES(permit.character_id,permit.operation_id,root.character_revision,root.character_revision+1,
            permit.world_id,permit.from_channel_id,permit.channel_id,now_seconds,
            'CHANNEL_TRANSFER',root.name,root.name,1,1);
        INSERT INTO game_character_pending_channel_placements(character_id,operation_id)
        VALUES(permit.character_id,permit.operation_id);
    ELSE
        INSERT INTO game_character_world_transfers
            (character_id,operation_id,old_revision,new_revision,from_world_id,to_world_id,occurred_at,
             purpose,old_name,new_name,old_lifecycle,new_lifecycle,admin_placement)
        VALUES(permit.character_id,permit.operation_id,root.character_revision,root.character_revision+1,
            permit.from_world_id,permit.world_id,now_seconds,'WORLD_TRANSFER',root.name,root.name,1,1,true);
    END IF;
    UPDATE game_character_roots SET world_id=permit.world_id,character_revision=root.character_revision+1
    WHERE character_id=permit.character_id;
    IF permit.channel_id IS NULL THEN
        PERFORM game_admin_rebind_placed_character(permit,now_seconds);
    END IF;
    RETURN true;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_apply_character_placement(jsonb,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_apply_character_placement(jsonb,text) TO oteryn_game_control;

-- Record the complete receipt and attempt together only after a domain writer
-- has staged the operation's proof in this transaction.
CREATE OR REPLACE FUNCTION game_admin_finalize_offline_receipt(
    p_request jsonb,p_agent text,p_binding text,p_canonical bytea,p_params_digest text,
    p_result jsonb,p_preview jsonb,p_preview_revision text
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    delivery uuid := (p_request->>'request_id')::uuid;
    committing_operation uuid := (p_request->>'admin_operation_id')::uuid;
    operation text := p_request->>'operation';
    result jsonb := p_result->'result';
    is_preview boolean := (p_request->>'dry_run')::boolean;
    ledger uuid := uuidv7();
    completed timestamptz := clock_timestamp();
    receipt jsonb;
BEGIN
    IF NOT game_admin_offline_authorized(p_request,p_agent)
        OR p_result->>'operation' IS DISTINCT FROM operation
        OR convert_from(p_canonical,'UTF8')::jsonb IS DISTINCT FROM p_request-'signature'
        OR p_binding !~ '^[a-zA-Z0-9_-]{43}$' OR p_params_digest !~ '^[a-zA-Z0-9_-]{43}$'
        OR operation NOT IN ('character.transfer.placement','character.item.confiscate',
                             'character.item.compensate','player.stats.set')
    THEN RETURN NULL; END IF;
    IF is_preview THEN
        IF NOT EXISTS (SELECT FROM admin_effect_previews p WHERE p.request_id=delivery
                        AND p.preview_digest=p_preview->>'digest' AND p.valid_until>completed)
        THEN RETURN NULL; END IF;
    ELSIF p_preview IS DISTINCT FROM 'null'::jsonb THEN
        RETURN NULL;
    ELSIF operation='character.transfer.placement' THEN
        IF NOT EXISTS (SELECT FROM game_character_placement_commits pc
                       JOIN game_character_placement_reservations p USING(reservation_ref)
                       WHERE pc.operation_id=committing_operation
                         AND pc.created_xact_id=pg_current_xact_id()
                         AND result->>'character_id'=p.character_id::text
                         AND result->>'character_revision'=pc.new_revision::text)
        THEN RETURN NULL; END IF;
    ELSIF operation='character.item.confiscate' THEN
        IF NOT EXISTS (SELECT FROM game_admin_item_confiscations c
                        WHERE c.operation_id=committing_operation
                          AND c.item_instance_id=(result->>'item_instance_id')::uuid
                          AND c.created_xact_id=pg_current_xact_id())
        THEN RETURN NULL; END IF;
    ELSIF operation='character.item.compensate' THEN
        IF NOT EXISTS (SELECT FROM game_admin_item_compensation_grants g
                        WHERE g.operation_id=committing_operation
                          AND g.item_instance_id=(result->>'item_instance_id')::uuid
                          AND g.created_xact_id=pg_current_xact_id())
        THEN RETURN NULL; END IF;
    ELSIF NOT EXISTS (SELECT FROM game_adm_g10_stats_receipts s
                      WHERE s.operation_id=committing_operation
                        AND s.character_id=(p_request #>> '{target,character_id}')::uuid
                        AND s.created_xact_id=pg_current_xact_id())
    THEN RETURN NULL; END IF;

    receipt := jsonb_build_object('ledger_id',ledger,'request_id',delivery,'operation_id',committing_operation,
        'completed_at',to_char(timezone('UTC',completed),'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
        'preview',p_preview,'result',p_result);
    IF p_preview_revision IS NOT NULL THEN
        receipt := receipt || jsonb_build_object('preview_revision',p_preview_revision);
    END IF;
    INSERT INTO admin_command_ledger(ledger_id,request_id,admin_operation_id,operation,operation_version,
        params_digest,canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,started_at,
        finished_at,agent_id)
    VALUES(ledger,delivery,committing_operation,operation,(p_request->>'operation_version')::integer,p_params_digest,
        p_canonical,p_request->>'signer_key_id',p_request #>> '{actor,admin_id}',p_request->>'risk_class',
        p_request->'target','succeeded',CASE WHEN is_preview THEN '[]'::jsonb ELSE jsonb_build_array(p_result) END,
        transaction_timestamp(),completed,p_agent);
    INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
    VALUES(committing_operation,delivery,p_binding,receipt);
    IF game_admin_record_effect_attempt(p_request,p_agent,receipt) <> 'registered' THEN
        RAISE EXCEPTION 'Offline delivery lost its owner before receipt commit' USING ERRCODE='23514';
    END IF;
    RETURN receipt;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_finalize_offline_receipt(jsonb,text,text,bytea,text,jsonb,jsonb,text)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_finalize_offline_receipt(jsonb,text,text,bytea,text,jsonb,jsonb,text)
    TO oteryn_game_control;

-- A runtime login's route is provisioned by the migration owner. Session
-- settings and caller arguments cannot choose an owner, epoch, or route.
CREATE TABLE IF NOT EXISTS game_admin_runtime_refusal_routes (
    login name NOT NULL,
    route text NOT NULL REFERENCES admin_effect_owners(route),
    PRIMARY KEY (login,route)
);
REVOKE ALL ON game_admin_runtime_refusal_routes FROM PUBLIC;

REVOKE EXECUTE ON FUNCTION game_admin_reconcile_local_effect(jsonb,text,bigint,text)
    FROM oteryn_game_control,oteryn_game_runtime,oteryn_game_admin_agent;
REVOKE EXECUTE ON FUNCTION game_admin_reconcile_effect_ledger(text,uuid,text,uuid,text,bigint,text)
    FROM oteryn_game_control;

CREATE OR REPLACE FUNCTION game_admin_reconcile_runtime_refusal(p_delivery uuid)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    original record;
BEGIN
    SELECT a.request_id,a.operation_id,a.envelope,a.state,c.issuer,c.intent_digest,o.agent_id,o.owner_epoch
      INTO original
      FROM admin_effect_attempts a JOIN admin_effect_commands c USING(operation_id)
      JOIN admin_effect_owners o USING(route)
      JOIN game_admin_runtime_refusal_routes r USING(route)
     WHERE r.login=session_user AND a.request_id=p_delivery
       AND a.agent_id=o.agent_id AND a.owner_epoch=o.owner_epoch;
    IF NOT FOUND THEN RETURN NULL; END IF;
    IF original.state='no_effect' THEN
        RETURN game_admin_resolve_effect_attempt(original.issuer,original.operation_id,original.intent_digest,
            original.request_id,original.agent_id,original.owner_epoch,NULL,false)->'receipt';
    END IF;
    IF original.state<>'pending' OR (original.envelope->>'expires_at')::timestamptz>clock_timestamp()
    THEN RETURN NULL; END IF;
    RETURN game_admin_resolve_effect_attempt(original.issuer,original.operation_id,original.intent_digest,
        original.request_id,original.agent_id,original.owner_epoch,'ADM_EXPIRED',false)->'receipt';
END;
$$;
REVOKE ALL ON FUNCTION game_admin_reconcile_runtime_refusal(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_runtime_refusal(uuid) TO oteryn_game_runtime;

-- Recheck a terminal reason independently of the CLI's proposed diagnosis.
-- An inconclusive read leaves the attempt pending for reconciliation.
CREATE OR REPLACE FUNCTION game_admin_confirm_offline_refusal(p_request jsonb,p_issuer text,p_reason text)
RETURNS boolean LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    op text := p_request->>'operation';
    args jsonb := p_request->'params';
    subject jsonb := p_request->'target';
    actor_id uuid := (subject->>'character_id')::uuid;
    target_account uuid := (subject->>'account_ref')::uuid;
    target_world uuid := (subject->>'world_id')::uuid;
    target_item uuid := (args->>'item_instance_id')::uuid;
    target_loss uuid := (args->>'loss_id')::uuid;
    requested_quantity bigint := (args->>'quantity')::bigint;
    target_line uuid := (args->>'line_id')::uuid;
BEGIN
    RETURN coalesce(CASE p_reason
    WHEN 'ADM_EXPIRED' THEN clock_timestamp()>=(p_request->>'expires_at')::timestamptz
        OR clock_timestamp()+interval '30 seconds'<(p_request->>'issued_at')::timestamptz
    WHEN 'ADM_TARGET_NOT_FOUND' THEN NOT EXISTS (
        SELECT FROM game_character_roots r WHERE r.character_id=actor_id AND r.account_id=target_account AND r.world_id=target_world)
    WHEN 'ADM_CONTROL_MISSING' THEN p_request->>'dry_run'='false'
        AND (args->>'preview_digest' IS NULL OR (p_request->>'risk_class'='R4'
            AND jsonb_array_length(p_request->'approvals') IS DISTINCT FROM 1))
    WHEN 'ADM_FORBIDDEN' THEN NOT EXISTS (
        SELECT FROM admin_effect_authority h CROSS JOIN LATERAL jsonb_array_elements(h.grants) g(value)
         WHERE h.singleton AND g.value->>'operation'=op
           AND g.value->'version'=p_request->'operation_version'
           AND g.value->>'permission'=p_request #>> '{actor,permission}'
           AND g.value->>'admin_id'=p_request #>> '{actor,admin_id}'
           AND g.value->'target' @> subject
    ) OR (p_request->>'dry_run'='false' AND p_request->>'risk_class'='R4' AND
        game_admin_current_effect_approval(p_request,
             (SELECT revision FROM admin_effect_authority WHERE singleton)) IS NULL)
    WHEN 'ADM_PREVIEW_STALE' THEN p_request->>'dry_run'='false' AND (
        NOT EXISTS (SELECT FROM admin_effect_previews p
                    WHERE p.preview_digest=args->>'preview_digest' AND p.valid_until>clock_timestamp())
        OR (op='character.transfer.placement' AND EXISTS (
            SELECT FROM game_character_roots r WHERE r.character_id=actor_id AND r.account_id=target_account
              AND r.character_revision::text<>args->>'expected_character_revision'
        ))
        OR (op='character.transfer.placement' AND EXISTS (
            SELECT FROM admin_effect_previews p
             WHERE p.preview_digest=args->>'preview_digest'
               AND NOT EXISTS (
                   SELECT FROM game_admin_lock_ready_channel(
                       coalesce((args #>> '{placement,target_world_id}')::uuid,target_world),
                       (args #>> '{placement,target_channel_id}')::uuid,true
                   ) d
                    WHERE p.preview #>> '{impact,destination_fence}' = rtrim(translate(
                        encode(sha256(convert_to(format('["%s","%s","%s","%s"]',d.channel_id,
                          d.ownership_generation,d.holder_registration_revision,d.publication_revision),
                       'UTF8')),'base64'),'+/','-_'),'=')
               )
        )))
    WHEN 'ADM_PRECONDITION_FAILED' THEN EXISTS (
        SELECT FROM game_durability_reconnect_sessions s
         WHERE s.character_id=actor_id AND s.session_state IN (1,2)
    ) OR (op='character.transfer.placement' AND NOT EXISTS (
        SELECT FROM game_character_placement_reservations r
         WHERE r.reservation_ref=(args->>'capacity_reservation_ref')::uuid
           AND r.account_id=target_account AND r.character_id=actor_id AND r.expires_at>clock_timestamp()
    ))
    WHEN 'ADM_RISK_CLASS_MISMATCH' THEN
        (op IN ('character.transfer.placement','character.item.confiscate') AND p_request->>'risk_class'<>'R4')
        OR (op='character.item.compensate' AND requested_quantity>20 AND p_request->>'risk_class'<>'R4')
    WHEN 'ADM_LIMIT_EXCEEDED' THEN op='character.item.confiscate' AND
        (requested_quantity NOT BETWEEN 1 AND 100
            OR (args->>'expected_custody_revision')::numeric>=18446744073709551615)
    WHEN 'QUANTITY_LIMIT' THEN op='character.item.compensate' AND requested_quantity NOT BETWEEN 1 AND 100
    WHEN 'LOSS_ALLOWANCE_EXCEEDED' THEN op='character.item.compensate' AND EXISTS (
        SELECT FROM game_admin_item_losses l WHERE l.loss_id=target_loss AND l.account_id=target_account
           AND l.character_id=actor_id AND l.world_id=target_world AND l.remaining<requested_quantity)
    WHEN 'INVENTORY_CAPACITY' THEN op='character.item.compensate' AND EXISTS (
        SELECT FROM game_character_inbox_counters i JOIN game_character_roots r USING(character_id)
         WHERE i.character_id=actor_id AND r.account_id=target_account AND r.world_id=target_world
           AND i.committed+i.market_reserved>=10000)
    WHEN 'CORRECTION_ALREADY_APPLIED' THEN
        (op='character.item.confiscate' AND EXISTS (
            SELECT FROM game_admin_item_confiscations c WHERE c.issuer=p_issuer AND c.line_id=target_line))
        OR (op='character.item.compensate' AND EXISTS (
            SELECT FROM game_admin_item_compensation_grants g WHERE g.issuer=p_issuer AND g.line_id=target_line))
    WHEN 'ITEM_HELD_IN_ESCROW' THEN op='character.item.confiscate' AND EXISTS (
        SELECT FROM game_bazaar_item_locations l JOIN game_bazaar_escrows e USING(escrow_id)
         WHERE l.item_instance_id=target_item AND e.seller_character_id=actor_id
           AND e.seller_account_id=target_account AND e.world_id=target_world)
    WHEN 'ITEM_CUSTODY_MISMATCH' THEN op='character.item.confiscate' AND NOT EXISTS (
        SELECT FROM game_item_container_entries e
        JOIN game_item_container_slots b ON b.character_id=e.character_id AND b.world_id=e.world_id
                                         AND b.item_instance_id=e.parent_item_instance_id
        JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id AND i.world_id=e.world_id
         WHERE e.item_instance_id=target_item AND e.character_id=actor_id AND e.world_id=target_world AND i.lifecycle=1
           AND NOT EXISTS(SELECT FROM game_item_container_entries c WHERE c.parent_item_instance_id=target_item)
           AND NOT EXISTS(SELECT FROM game_item_corpse_container_entries c WHERE c.parent_item_instance_id=target_item)
           AND NOT EXISTS(SELECT FROM game_item_nested_entries c WHERE c.parent_item_instance_id=target_item))
    WHEN 'PROVENANCE_UNVERIFIED' THEN
        (op='character.item.compensate' AND NOT EXISTS (
            SELECT FROM game_admin_item_losses l WHERE l.loss_id=target_loss AND l.account_id=target_account
               AND l.character_id=actor_id AND l.world_id=target_world AND l.source_item_id=(args->>'provenance_ref')::uuid))
        OR (op='character.item.confiscate' AND EXISTS (
            SELECT FROM game_item_instances i WHERE i.item_instance_id=target_item AND i.world_id=target_world
               AND i.minted_transaction_id<>(args->>'provenance_ref')::uuid))
    WHEN 'INVALID_ITEM_DEFINITION' THEN
        (op='character.item.compensate' AND EXISTS (
            SELECT FROM game_admin_item_losses l WHERE l.loss_id=target_loss AND l.account_id=target_account
               AND l.character_id=actor_id AND l.world_id=target_world
               AND ((l.definition_key,l.definition_revision)<>(args->>'item_definition_key',args->>'definition_revision')
                   OR NOT game_admin_compensation_definition_current(target_world,l.content_digest))))
        OR (op='character.item.confiscate' AND EXISTS (
            SELECT FROM game_item_instances i WHERE i.item_instance_id=target_item AND i.world_id=target_world
               AND ((i.definition_production_key,i.definition_revision_ref)
                   <>(args->>'item_definition_key',args->>'definition_revision') OR lower(i.definition_family)<>'item')))
    ELSE false END,false);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_confirm_offline_refusal(jsonb,text,text) FROM PUBLIC;

CREATE OR REPLACE FUNCTION game_admin_reconcile_offline_refusal(p_request jsonb,p_agent text,p_reason text)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    original record;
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
    IF NOT game_admin_confirm_offline_refusal(p_request,original.issuer,p_reason) THEN RETURN NULL; END IF;
    RETURN game_admin_resolve_effect_attempt(original.issuer,original.operation_id,original.intent_digest,
        original.request_id,original.agent_id,original.owner_epoch,p_reason,false)->'receipt';
END;
$$;
REVOKE ALL ON FUNCTION game_admin_reconcile_offline_refusal(jsonb,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_offline_refusal(jsonb,text,text) TO oteryn_game_control;

-- The stats caller computes the native formula under the Character lock.
-- Only the exact approved fields and a successor of that locked snapshot
-- can enter the stats owner transaction.
CREATE OR REPLACE FUNCTION game_admin_apply_offline_stats(
    p_request jsonb,p_agent text,p_before jsonb,p_after jsonb,p_formula bytea,p_intent bytea
) RETURNS uuid LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    subject jsonb := p_request->'target';
    args jsonb := p_request->'params';
    changes jsonb := args->'changes';
    actor_id uuid := (subject->>'character_id')::uuid;
    account uuid := (subject->>'account_ref')::uuid;
    world uuid := (subject->>'world_id')::uuid;
    op_id uuid := (p_request->>'admin_operation_id')::uuid;
    revision_before numeric := (p_before->>'character_revision')::numeric;
    revision_after numeric := (p_after->>'character_revision')::numeric;
    editable text[] := ARRAY['character_revision','level','total_experience','magic','skills',
                             'stamina_minutes','saved_vitals','capacity_override','blessings'];
    skill_names text[] := ARRAY['fist','club','sword','axe','distance','shielding','fishing'];
    skill_name text;
    expected_skill jsonb;
    skill_idx integer;
    source_issuer text;
    environment_name text;
    approved jsonb;
    signed_change jsonb;
    occurrence uuid := uuidv7();
    before_families bigint[];
    after_families bigint[];
    event uuid;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'player.stats.set'
        OR p_request->>'dry_run' IS DISTINCT FROM 'false'
        OR NOT game_admin_offline_authorized(p_request,p_agent)
        OR octet_length(p_formula)<>32 OR octet_length(p_intent)<>32
        OR revision_before IS DISTINCT FROM (args->>'expected_character_revision')::numeric
        OR revision_after IS DISTINCT FROM revision_before+1
        OR p_before-editable IS DISTINCT FROM p_after-editable
    THEN RETURN NULL; END IF;
    SELECT c.issuer,p.preview->'impact' INTO source_issuer,approved
      FROM admin_effect_previews p JOIN admin_effect_attempts draft USING(request_id)
      JOIN admin_effect_commands issuer ON issuer.operation_id=draft.operation_id
      JOIN admin_effect_commands c ON c.operation_id=op_id AND c.issuer=issuer.issuer
     WHERE p.preview_digest=args->>'preview_digest' AND p.valid_until>clock_timestamp()
       AND draft.state='committed' AND draft.envelope->>'operation'='player.stats.set'
       AND draft.envelope->'target'=subject AND draft.envelope #> '{params,changes}'=changes
       AND draft.envelope #>> '{actor,admin_id}'=p_request #>> '{actor,admin_id}'
       AND p.preview->>'intent_digest'=
           rtrim(translate(encode(p_intent,'base64'),'+/','-_'),'=');
    IF NOT FOUND OR approved->>'character_revision' IS DISTINCT FROM revision_before::text
       OR approved->>'next_character_revision' IS DISTINCT FROM revision_after::text
       OR approved->>'lease_generation' IS DISTINCT FROM p_before->>'lease_generation'
       OR approved->>'admission_revision' IS DISTINCT FROM p_before->>'admission_revision'
    THEN RETURN NULL; END IF;
    environment_name := approved->>'environment';
    LOCK TABLE game_durability_admission_account_guards,game_durability_admission_character_guards,
               game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT;
    PERFORM game_admin_lock_character_account(account,false);
    IF NOT EXISTS (SELECT FROM game_admin_lock_character_root(actor_id) r
                    WHERE r.account_id=account AND r.world_id=world AND r.lifecycle=1
                      AND r.character_revision=revision_before)
        OR NOT EXISTS (SELECT FROM game_durability_admission_character_guards g
                        WHERE g.character_id=actor_id AND g.account_id=account AND g.world_id=world
                          AND g.eligible AND g.holder_game_session_id IS NULL
                          AND g.lease_generation=(p_before->>'lease_generation')::numeric
                          AND g.publication_revision=(p_before->>'admission_revision')::numeric)
        OR EXISTS (SELECT FROM game_durability_reconnect_sessions s
                    WHERE s.character_id=actor_id AND s.session_state IN (1,2))
        OR EXISTS (SELECT FROM game_character_pending_respawns p WHERE p.character_id=actor_id)
        OR EXISTS (SELECT FROM game_store_character_service_reservations p
                    WHERE p.character_id=actor_id AND p.state=1)
        OR EXISTS (SELECT FROM game_activity_handoff_participants p JOIN game_activity_handoff_groups g USING(handoff_id)
                    WHERE p.character_id=actor_id AND g.state=1)
    THEN RETURN NULL; END IF;
    signed_change := changes->'progression';
    IF (p_after->>'level')::bigint IS DISTINCT FROM
           coalesce((signed_change->>'level')::bigint,(p_before->>'level')::bigint)
        OR (p_after->>'total_experience')::bigint IS DISTINCT FROM
           coalesce((signed_change->>'total_experience')::bigint,(p_before->>'total_experience')::bigint)
        OR p_after->'stamina_minutes' IS DISTINCT FROM coalesce(changes->'stamina_minutes',p_before->'stamina_minutes')
        OR p_after->'blessings' IS DISTINCT FROM coalesce(changes->'blessings',p_before->'blessings')
        OR (p_after->>'capacity_override')::bigint IS DISTINCT FROM
           coalesce((changes->>'capacity_centi_ounces')::bigint,(p_before->>'capacity_override')::bigint)
        OR (p_before->'position_saved'='true'::jsonb AND
            p_after->'saved_vitals' IS DISTINCT FROM approved->'after_vitals')
        OR (p_before->'position_saved'='false'::jsonb AND
            p_after->'saved_vitals' IS DISTINCT FROM 'null'::jsonb)
    THEN RETURN NULL; END IF;
    signed_change := changes->'magic';
    IF p_after->'magic' IS DISTINCT FROM (CASE WHEN signed_change IS NULL THEN p_before->'magic'
        ELSE jsonb_build_array((signed_change->>'level')::integer,(signed_change->>'mana_spent')::bigint) END)
    THEN RETURN NULL; END IF;
    IF jsonb_array_length(p_before->'skills') IS DISTINCT FROM 7
        OR jsonb_array_length(p_after->'skills') IS DISTINCT FROM 7 THEN RETURN NULL; END IF;
    FOREACH skill_name IN ARRAY skill_names LOOP
        skill_idx := array_position(skill_names,skill_name)-1;
        signed_change := changes->'skills'->skill_name;
        expected_skill := CASE WHEN signed_change IS NULL THEN p_before->'skills'->skill_idx
            ELSE jsonb_build_array((signed_change->>'level')::integer,(signed_change->>'tries')::bigint) END;
        IF p_after->'skills'->skill_idx IS DISTINCT FROM expected_skill THEN RETURN NULL; END IF;
    END LOOP;
    SELECT array_agg((v.value#>>'{}')::bigint ORDER BY family.ordering,v.ordering)
      INTO before_families FROM jsonb_array_elements(jsonb_build_array(p_before->'magic') || (p_before->'skills'))
      WITH ORDINALITY family(value,ordering)
      CROSS JOIN LATERAL jsonb_array_elements(family.value) WITH ORDINALITY v(value,ordering);
    SELECT array_agg((v.value#>>'{}')::bigint ORDER BY family.ordering,v.ordering)
      INTO after_families FROM jsonb_array_elements(jsonb_build_array(p_after->'magic') || (p_after->'skills'))
      WITH ORDINALITY family(value,ordering)
      CROSS JOIN LATERAL jsonb_array_elements(family.value) WITH ORDINALITY v(value,ordering);
    INSERT INTO game_character_build_receipts
        (build_occurrence_id, command_binding, policy_digest, character_id,
        original_character_revision, committed_character_revision, cause,
        level_before, level_after, experience_before, experience_after,
        vocation_before, vocation_after,
        magic_level_before, mana_spent_before, fist_level_before, fist_tries_before,
        club_level_before, club_tries_before, sword_level_before, sword_tries_before,
        axe_level_before, axe_tries_before, distance_level_before, distance_tries_before,
        shielding_level_before, shielding_tries_before, fishing_level_before, fishing_tries_before,
        magic_level_after, mana_spent_after, fist_level_after, fist_tries_after,
        club_level_after, club_tries_after, sword_level_after, sword_tries_after,
        axe_level_after, axe_tries_after, distance_level_after, distance_tries_after,
        shielding_level_after, shielding_tries_after, fishing_level_after, fishing_tries_after,
        profile_revision, ruleset_revision, content_revision, simulation_revision,
        evidence_revision, declaration_revision, policy_revision, reward_revision,
        committed_at, stamina_minutes_before, stamina_minutes_after, offline_pool_s_before,
        offline_pool_s_after, offline_skill_before, offline_skill_after)
        SELECT occurrence,p_intent,p_formula,s.character_id,s.character_revision,s.character_revision+1,'admin_correction',
        s.level,(p_after->>'level')::integer,s.total_experience,(p_after->>'total_experience')::bigint,p_before->>'vocation',p_before->>'vocation',
        (before_families::bigint[])[1]::integer, (before_families::bigint[])[2], (before_families::bigint[])[3]::integer, (before_families::bigint[])[4],
        (before_families::bigint[])[5]::integer, (before_families::bigint[])[6], (before_families::bigint[])[7]::integer, (before_families::bigint[])[8],
        (before_families::bigint[])[9]::integer, (before_families::bigint[])[10], (before_families::bigint[])[11]::integer, (before_families::bigint[])[12],
        (before_families::bigint[])[13]::integer, (before_families::bigint[])[14], (before_families::bigint[])[15]::integer, (before_families::bigint[])[16],
        (after_families::bigint[])[1]::integer, (after_families::bigint[])[2], (after_families::bigint[])[3]::integer, (after_families::bigint[])[4],
        (after_families::bigint[])[5]::integer, (after_families::bigint[])[6], (after_families::bigint[])[7]::integer, (after_families::bigint[])[8],
        (after_families::bigint[])[9]::integer, (after_families::bigint[])[10], (after_families::bigint[])[11]::integer, (after_families::bigint[])[12],
        (after_families::bigint[])[13]::integer, (after_families::bigint[])[14], (after_families::bigint[])[15]::integer, (after_families::bigint[])[16],
        s.profile_revision,s.ruleset_revision,s.content_revision,s.simulation_revision,
        s.evidence_revision,s.declaration_revision,s.policy_revision,s.reward_revision,
        floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
        (p_before->>'stamina_minutes')::integer,(p_after->>'stamina_minutes')::integer,coalesce(b.offline_pool_s,43200),coalesce(b.offline_pool_s,43200),
        coalesce(b.offline_skill,-1),coalesce(b.offline_skill,-1)
        FROM game_character_progression_state s
        LEFT JOIN game_character_build_state b USING(character_id)
        WHERE s.character_id=actor_id AND s.character_revision=revision_before::numeric;
    IF NOT FOUND THEN RAISE EXCEPTION 'Stats correction lost the progression row' USING ERRCODE='23514'; END IF;
    INSERT INTO game_adm_g10_stats_receipts
        (environment,issuer,operation_id,build_occurrence_id,character_id,before_state,after_state)
    VALUES(environment_name,source_issuer,op_id,occurrence,actor_id,p_before,p_after);
    UPDATE game_character_roots SET character_revision=revision_after
     WHERE character_id=actor_id AND character_revision=revision_before;
    UPDATE game_character_progression_state SET character_revision=revision_after,level=(p_after->>'level')::integer,
        total_experience=(p_after->>'total_experience')::bigint
     WHERE character_id=actor_id AND character_revision=revision_before;
    INSERT INTO game_character_build_state
        (character_id, vocation, magic_level, mana_spent, fist_level, fist_tries,
        club_level, club_tries, sword_level, sword_tries,
        axe_level, axe_tries, distance_level, distance_tries,
        shielding_level, shielding_tries, fishing_level, fishing_tries,
        committed_character_revision, last_build_occurrence_id,
        offline_pool_s, offline_skill)
        SELECT b.character_id, b.vocation_after, b.magic_level_after, b.mana_spent_after, b.fist_level_after, b.fist_tries_after,
        b.club_level_after, b.club_tries_after, b.sword_level_after, b.sword_tries_after,
        b.axe_level_after, b.axe_tries_after, b.distance_level_after, b.distance_tries_after,
        b.shielding_level_after, b.shielding_tries_after, b.fishing_level_after, b.fishing_tries_after,
        b.committed_character_revision, b.build_occurrence_id,
        b.offline_pool_s_after, b.offline_skill_after
        FROM game_character_build_receipts b WHERE b.build_occurrence_id=occurrence
        ON CONFLICT (character_id) DO UPDATE SET vocation=EXCLUDED.vocation,
        magic_level=EXCLUDED.magic_level, mana_spent=EXCLUDED.mana_spent, fist_level=EXCLUDED.fist_level,
        fist_tries=EXCLUDED.fist_tries, club_level=EXCLUDED.club_level, club_tries=EXCLUDED.club_tries,
        sword_level=EXCLUDED.sword_level, sword_tries=EXCLUDED.sword_tries, axe_level=EXCLUDED.axe_level,
        axe_tries=EXCLUDED.axe_tries, distance_level=EXCLUDED.distance_level, distance_tries=EXCLUDED.distance_tries,
        shielding_level=EXCLUDED.shielding_level, shielding_tries=EXCLUDED.shielding_tries, fishing_level=EXCLUDED.fishing_level,
        fishing_tries=EXCLUDED.fishing_tries,
        committed_character_revision=EXCLUDED.committed_character_revision,
        last_build_occurrence_id=EXCLUDED.last_build_occurrence_id;
    IF p_after->'saved_vitals' IS DISTINCT FROM p_before->'saved_vitals' THEN
        UPDATE game_character_last_positions SET health=(p_after #>> '{saved_vitals,0}')::integer,
            mana=(p_after #>> '{saved_vitals,1}')::integer,
            character_lease_generation=(p_after->>'lease_generation')::numeric,write_sequence=write_sequence+1
         WHERE character_id=actor_id AND world_id=world
           AND character_lease_generation<=(p_after->>'lease_generation')::numeric;
        IF NOT FOUND THEN RAISE EXCEPTION 'Stats correction lost saved vitals' USING ERRCODE='23514'; END IF;
    END IF;
    IF p_after->'capacity_override' IS DISTINCT FROM p_before->'capacity_override' THEN
        INSERT INTO game_adm_g10_capacity(character_id,capacity_centi_ounces,build_occurrence_id)
        VALUES(actor_id,(p_after->>'capacity_override')::bigint,occurrence)
        ON CONFLICT(character_id) DO UPDATE SET capacity_centi_ounces=EXCLUDED.capacity_centi_ounces,
                                                build_occurrence_id=EXCLUDED.build_occurrence_id;
    END IF;
    PERFORM game_adm_g10_project_stamina_and_blessings(occurrence);
    INSERT INTO game_adm_g10_admin_outbox(environment,issuer,operation_id,operation,reason_ref,occurred_at)
    VALUES(environment_name,source_issuer,op_id,'player.stats.set',p_request #>> '{reason,ticket_ref}',
           floor(extract(epoch FROM clock_timestamp()))::bigint) RETURNING event_id INTO event;
    RETURN event;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_apply_offline_stats(jsonb,text,jsonb,jsonb,bytea,bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_apply_offline_stats(jsonb,text,jsonb,jsonb,bytea,bytea) TO oteryn_game_control;

GRANT SELECT (account_id,world_id,runtime_scope_world_id,runtime_scope_channel_id,
    game_session_id,current_generation,character_lease_generation)
    ON game_durability_reconnect_sessions TO oteryn_game_control;
GRANT SELECT (holder_game_session_id) ON game_durability_admission_account_guards TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_adm_g10_environment() TO oteryn_game_control;

REVOKE INSERT, UPDATE ON game_durability_admission_runtime_guards FROM oteryn_game_control;
REVOKE INSERT ON game_durability_admission_guard_history FROM oteryn_game_control;

CREATE OR REPLACE FUNCTION game_admin_lock_ready_channel(p_world uuid,p_channel uuid,p_destination boolean)
RETURNS TABLE(channel_id uuid,ownership_generation numeric,holder_node_id uuid,
              holder_registration_revision numeric,publication_revision numeric)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT a.channel_id,a.ownership_generation,a.holder_node_id,a.holder_registration_revision,g.publication_revision
      FROM game_runtime_scope_assignments a JOIN game_durability_admission_runtime_guards g
        USING(scope_key,ownership_generation)
     WHERE a.world_id=p_world AND (p_channel IS NULL OR a.channel_id=p_channel) AND a.scope_kind=1
       AND a.state=1 AND g.ready AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision)
       AND (NOT p_destination OR (
           game_runtime_scope_assignment_observation_valid(a.scope_key)
           AND NOT EXISTS (SELECT FROM admin_world_admission w WHERE w.world_id=a.world_id AND w.state<>'open')
           AND NOT EXISTS (SELECT FROM game_world_reset_jobs w WHERE w.world_id=a.world_id AND w.phase='RETIRING')
       ))
     ORDER BY a.channel_id LIMIT 1 FOR SHARE OF a,g
$$;
REVOKE ALL ON FUNCTION game_admin_lock_ready_channel(uuid,uuid,boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_lock_ready_channel(uuid,uuid,boolean) TO oteryn_game_control,oteryn_game_runtime;

-- The assignment writer can fence readiness only for the assignment whose
-- grant-checked decision and receipt it just wrote in this transaction.
CREATE OR REPLACE FUNCTION game_admin_fence_runtime_guard(p_scope bytea,p_change text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    previous game_durability_admission_runtime_guards;
    decided game_runtime_scope_assignment_receipts;
    key_bytes bytea := decode('03','hex') || p_scope;
    original bytea;
    prefix bytea;
    offset_precondition integer;
    offset_state integer;
    observed bigint;
    payload text;
BEGIN
    SELECT r.* INTO decided FROM game_runtime_scope_assignment_receipts r
    JOIN game_runtime_scope_assignments a USING(scope_key,source_revision,ownership_generation)
    WHERE r.scope_key=p_scope AND r.xmin=pg_current_xact_id()::xid;
    IF NOT FOUND THEN RETURN false; END IF;
    SELECT * INTO previous FROM game_durability_admission_runtime_guards g WHERE g.scope_key=p_scope FOR UPDATE;
    IF NOT FOUND OR previous.ownership_generation>decided.ownership_generation
        OR decided.fenced_publication_revision IS DISTINCT FROM previous.publication_revision+1
    THEN RETURN false; END IF;
    original := game_admin_offline_wire_payload(previous.change_json);
    prefix := key_bytes || game_admin_offline_wire_text(previous.source_authority) || decode('03','hex')
        || game_admin_offline_wire_u64(previous.source_revision)
        || game_admin_offline_wire_text(previous.decision_identity)
        || int8send(previous.source_observed_at) || game_admin_offline_wire_u64(previous.clock_uncertainty_seconds);
    IF substring(original FOR length(prefix)) IS DISTINCT FROM prefix THEN RETURN false; END IF;
    offset_precondition := length(prefix);
    offset_state := offset_precondition + CASE get_byte(original,offset_precondition)
        WHEN 1 THEN CASE get_byte(original,offset_precondition+1) WHEN 0 THEN 2 WHEN 1 THEN 10 END
        WHEN 2 THEN 9 END + 8;
    IF offset_state IS NULL OR substring(original FROM offset_state+1 FOR 10)
        IS DISTINCT FROM decode('03','hex') || game_admin_offline_wire_u64(previous.ownership_generation)
                         || boolsend(previous.ready) THEN RETURN false; END IF;
    observed := greatest(decided.decided_at,previous.source_observed_at);
    payload := game_admin_offline_wire_envelope(key_bytes ||
        game_admin_offline_wire_text(previous.source_authority) || decode('03','hex')
        || game_admin_offline_wire_u64(previous.source_revision+1)
        || game_admin_offline_wire_text(decided.decision_identity)
        || int8send(observed) || int8send(0) || decode('02','hex')
        || game_admin_offline_wire_u64(previous.publication_revision)
        || game_admin_offline_wire_u64(decided.fenced_publication_revision)
        || decode('03','hex') || game_admin_offline_wire_u64(decided.ownership_generation)
        || decode('00','hex') || substring(original FROM offset_state+11));
    IF p_change IS DISTINCT FROM payload THEN RETURN false; END IF;
    UPDATE game_durability_admission_runtime_guards SET ownership_generation=decided.ownership_generation,
        ready=false,publication_revision=decided.fenced_publication_revision,
        source_revision=previous.source_revision+1,decision_identity=decided.decision_identity,
        source_observed_at=observed,clock_uncertainty_seconds=0,change_json=payload
    WHERE scope_key=p_scope;
    INSERT INTO game_durability_admission_guard_history
        (guard_key,publication_revision,source_authority,source_revision,decision_identity,change_json)
    VALUES(key_bytes,decided.fenced_publication_revision,previous.source_authority,previous.source_revision+1,
           decided.decision_identity,payload);
    RETURN true;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_fence_runtime_guard(bytea,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_fence_runtime_guard(bytea,text) TO oteryn_game_control;

-- Preserve the control plane's signed reconciliation cut without granting it
-- the ability to invent a terminal refusal for a current pending delivery.
CREATE OR REPLACE FUNCTION game_admin_reconcile_effect_ledger(
    p_issuer text,p_operation uuid,p_intent text,p_previous_request uuid,
    p_agent text,p_epoch bigint,p_close_reason text
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    retained record;
    proven text;
BEGIN
    SELECT a.envelope,a.state,a.owner_epoch AS old_epoch,o.agent_id,o.owner_epoch
      INTO retained
      FROM admin_effect_commands c JOIN admin_effect_attempts a USING(operation_id)
      JOIN admin_effect_owners o USING(route)
     WHERE c.operation_id=p_operation AND c.issuer=p_issuer AND c.intent_digest=p_intent
       AND a.request_id=p_previous_request AND o.agent_id=p_agent AND o.owner_epoch=p_epoch
    ;
    IF NOT FOUND THEN RETURN NULL; END IF;
    IF retained.state='pending' AND p_close_reason IS NOT NULL THEN
        IF retained.old_epoch<retained.owner_epoch THEN
            proven := 'ADM_AGENT_SUPERSEDED';
        ELSIF (p_close_reason='ADM_EXPIRED'
               AND (retained.envelope->>'expires_at')::timestamptz<=clock_timestamp())
            OR (p_close_reason='ADM_FORBIDDEN' AND NOT EXISTS (
                SELECT FROM admin_effect_authority h CROSS JOIN LATERAL jsonb_array_elements(h.grants) g(value)
                 WHERE h.singleton AND g.value->>'operation'=retained.envelope->>'operation'
                   AND g.value->'version'=retained.envelope->'operation_version'
                   AND g.value->>'permission'=retained.envelope #>> '{actor,permission}'
                   AND g.value->>'admin_id'=retained.envelope #>> '{actor,admin_id}'
                   AND (g.value->'target') @> (retained.envelope->'target')
            ))
            OR (retained.envelope->>'operation' IN ('character.transfer.placement',
                   'character.item.confiscate','character.item.compensate','player.stats.set')
                AND game_admin_confirm_offline_refusal(retained.envelope,p_issuer,p_close_reason))
        THEN proven := p_close_reason; END IF;
    END IF;
    RETURN game_admin_resolve_effect_attempt(p_issuer,p_operation,p_intent,p_previous_request,
        retained.agent_id,retained.owner_epoch,proven,false);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_reconcile_effect_ledger(text,uuid,text,uuid,text,bigint,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_effect_ledger(text,uuid,text,uuid,text,bigint,text)
    TO oteryn_game_control;
