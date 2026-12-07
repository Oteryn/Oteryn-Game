-- Match ADM-01 clock tolerance and close or recover outbound deliveries.

CREATE OR REPLACE FUNCTION game_admin_authorize_effect(
    p_request jsonb, p_targets jsonb, p_required boolean
) RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    snapshot public.admin_effect_authority;
    requester text := p_request #>> '{actor,admin_id}';
    approver text;
    approval_revision bigint;
    permission text := p_request #>> '{actor,permission}';
    binding jsonb;
    target jsonb;
    expires timestamptz;
BEGIN
    SELECT * INTO STRICT snapshot FROM public.admin_effect_authority
    WHERE singleton FOR SHARE;
    IF snapshot.revision = 0 THEN
        RETURN CASE WHEN p_required IS FALSE THEN 'disabled' ELSE 'forbidden' END;
    END IF;
    IF p_request->>'kind' IS DISTINCT FROM 'command'
        OR requester IS NULL OR requester = '' OR permission IS NULL OR permission = ''
        OR jsonb_typeof(p_request->'target') IS DISTINCT FROM 'object'
        OR jsonb_typeof(p_targets) IS DISTINCT FROM 'array'
        OR jsonb_array_length(p_targets) NOT BETWEEN 1 AND 64 THEN
        RETURN 'forbidden';
    END IF;
    expires := (p_request->>'expires_at')::timestamptz;
    IF expires IS NULL OR p_request->>'issued_at' IS NULL OR clock_timestamp() >= expires
        OR clock_timestamp() + interval '30 seconds' < (p_request->>'issued_at')::timestamptz THEN
        RETURN 'expired';
    END IF;
    IF p_request->>'risk_class' = 'R4' AND p_request->>'dry_run' = 'false' THEN
        IF jsonb_array_length(p_request->'approvals') IS DISTINCT FROM 1 THEN
            RETURN 'forbidden';
        END IF;
        approver := p_request #>> '{approvals,0,admin_id}';
        IF approver IS NULL OR approver = '' OR approver = requester THEN
            RETURN 'forbidden';
        END IF;
        approval_revision := public.game_admin_current_effect_approval(p_request, snapshot.revision);
        IF approval_revision IS NULL THEN RETURN 'forbidden'; END IF;
    END IF;
    FOR target IN SELECT value FROM jsonb_array_elements(p_targets) LOOP
        IF jsonb_typeof(target) IS DISTINCT FROM 'object'
            OR NOT target @> jsonb_strip_nulls(p_request->'target') THEN
            RETURN 'forbidden';
        END IF;
        binding := jsonb_build_object(
            'operation', p_request->'operation', 'version', p_request->'operation_version',
            'permission', permission, 'target', target
        );
        IF NOT EXISTS (SELECT FROM jsonb_array_elements(snapshot.grants) g(value)
            WHERE g.value = binding || jsonb_build_object('admin_id', requester))
            OR (approver IS NOT NULL AND NOT EXISTS (
                SELECT FROM jsonb_array_elements(snapshot.grants) g(value)
                WHERE g.value = binding || jsonb_build_object('admin_id', approver))) THEN
            RETURN 'forbidden';
        END IF;
    END LOOP;
    INSERT INTO public.admin_effect_authorization_audit
        (request_id, operation_id, authority_revision, requester, approver,
         approval_id, approval_revision, permission, targets, expires_at)
    VALUES
        ((p_request->>'request_id')::uuid, (p_request->>'admin_operation_id')::uuid,
         snapshot.revision, requester, approver, p_request #>> '{approvals,0,approval_id}',
         approval_revision, permission, p_targets, expires);
    RETURN 'authorized';
END;
$$;

CREATE FUNCTION game_admin_resolve_effect_attempt(
    p_issuer text, p_operation uuid, p_intent text, p_previous_request uuid,
    p_agent text, p_epoch bigint, p_close_reason text, p_local boolean
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    route_key text;
    holder public.admin_effect_owners;
    command public.admin_effect_commands;
    attempt public.admin_effect_attempts;
BEGIN
    SELECT route INTO route_key FROM public.admin_effect_commands
    WHERE operation_id = p_operation AND issuer = p_issuer AND intent_digest = p_intent;
    IF NOT FOUND THEN RETURN NULL; END IF;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch THEN
        RETURN NULL;
    END IF;
    SELECT * INTO STRICT command FROM public.admin_effect_commands WHERE operation_id = p_operation FOR UPDATE;
    SELECT * INTO attempt FROM public.admin_effect_attempts
    WHERE request_id = p_previous_request AND operation_id = p_operation FOR UPDATE;
    IF NOT FOUND OR attempt.owner_epoch > holder.owner_epoch THEN RETURN NULL; END IF;

    -- The same attempt row lock fences writers. Activated effects cannot commit
    -- after their expiry, even if execution began before this recovery read.
    IF p_local AND p_close_reason IS NULL AND attempt.state = 'pending'
        AND clock_timestamp() >= (attempt.envelope->>'expires_at')::timestamptz THEN
        p_close_reason := 'ADM_EXPIRED';
    END IF;
    IF attempt.state = 'pending' AND p_close_reason IS NOT NULL THEN
        IF attempt.owner_epoch < holder.owner_epoch THEN
            p_close_reason := 'ADM_AGENT_SUPERSEDED';
        ELSIF attempt.agent_id IS DISTINCT FROM p_agent OR (NOT p_local AND p_close_reason NOT IN (
            'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
            'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
        )) THEN
            RETURN NULL;
        END IF;
        attempt.state := 'no_effect';
        attempt.receipt := jsonb_build_object(
            'ledger_id', gen_random_uuid(), 'reason', p_close_reason,
            'closed_at', clock_timestamp()
        );
        UPDATE public.admin_effect_attempts SET state = attempt.state, receipt = attempt.receipt
        WHERE request_id = attempt.request_id;
    END IF;

    RETURN jsonb_build_object(
        'contract', 'oteryn.admin-effect-ledger.v1',
        'issuer', command.issuer, 'admin_operation_id', p_operation, 'intent_digest', command.intent_digest,
        'request_id', p_previous_request, 'original_agent_id', attempt.agent_id,
        'original_owner_epoch', attempt.owner_epoch, 'current_agent_id', p_agent,
        'current_owner_epoch', p_epoch, 'status', CASE WHEN attempt.state = 'pending' THEN 'issued_unknown' ELSE attempt.state END,
        'receipt', attempt.receipt
    );
END;
$$;

CREATE OR REPLACE FUNCTION game_admin_reconcile_effect_ledger(
    p_issuer text, p_operation uuid, p_intent text, p_previous_request uuid,
    p_agent text, p_epoch bigint, p_close_reason text
) RETURNS jsonb LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT public.game_admin_resolve_effect_attempt($1,$2,$3,$4,$5,$6,$7,false)
$$;

CREATE FUNCTION game_admin_resolve_local_effect(
    p_request jsonb, p_agent text, p_epoch bigint, p_not_issued_reason text
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    active boolean;
    delivery_id uuid;
    legacy_binding text;
    command public.admin_effect_commands;
    prior public.admin_effect_attempts;
BEGIN
    IF pg_input_is_valid(p_request->>'request_id', 'uuid') IS NOT TRUE THEN
        RETURN '{"no_attempt":true}'::jsonb;
    END IF;
    delivery_id := (p_request->>'request_id')::uuid;
    SELECT EXISTS (SELECT FROM public.admin_effect_authority WHERE singleton AND revision > 0)
    INTO active;
    IF active THEN
        SELECT * INTO prior FROM public.admin_effect_attempts WHERE request_id = delivery_id;
    END IF;
    IF prior.request_id IS NULL THEN
        -- A delivery journaled while authority was disabled can still recover
        -- from its original receipt. Bind recovery to the exact old envelope.
        SELECT d.binding INTO legacy_binding FROM public.admin_result_delivery d
        WHERE d.agent_id = p_agent AND d.request_id = delivery_id AND d.request = p_request;
        IF FOUND OR NOT active THEN
            RETURN jsonb_build_object('legacy', true, 'binding', legacy_binding);
        END IF;
        RETURN '{"no_attempt":true}'::jsonb;
    END IF;
    IF prior.envelope IS DISTINCT FROM p_request OR prior.owner_epoch IS DISTINCT FROM p_epoch
        OR prior.agent_id IS DISTINCT FROM p_agent THEN
        RETURN NULL;
    END IF;
    SELECT * INTO STRICT command FROM public.admin_effect_commands WHERE operation_id = prior.operation_id;
    RETURN public.game_admin_resolve_effect_attempt(
        command.issuer, command.operation_id, command.intent_digest, prior.request_id,
        p_agent, p_epoch, p_not_issued_reason, true
    );
END;
$$;

CREATE OR REPLACE FUNCTION game_admin_can_publish_attempt(p_request jsonb, p_agent text, p_epoch bigint)
RETURNS boolean LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT NOT EXISTS (SELECT FROM public.admin_effect_authority WHERE singleton AND revision > 0)
    OR (
        NOT EXISTS (
            SELECT FROM public.admin_effect_attempts a
            WHERE a.request_id = (p_request->>'request_id')::uuid
        )
        AND NOT EXISTS (
            SELECT FROM public.admin_result_delivery d
            WHERE d.agent_id = p_agent AND d.request_id = (p_request->>'request_id')::uuid
              AND d.request IS DISTINCT FROM p_request
        )
    ) OR EXISTS (
            SELECT FROM public.admin_effect_attempts a
            JOIN public.admin_effect_commands c USING (operation_id)
            JOIN public.admin_effect_owners o USING (route)
            WHERE a.request_id = (p_request->>'request_id')::uuid AND a.envelope = p_request
              AND a.agent_id = p_agent AND a.owner_epoch = p_epoch
              AND a.state IN ('committed', 'no_effect')
              AND o.agent_id = p_agent AND o.owner_epoch = p_epoch
        )
$$;

REVOKE ALL ON FUNCTION game_admin_resolve_effect_attempt(text,uuid,text,uuid,text,bigint,text,boolean),
    game_admin_resolve_local_effect(jsonb,text,bigint,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_resolve_local_effect(jsonb,text,bigint,text)
    TO oteryn_game_admin_agent;

-- Earlier agents could save a response before checking attempt state.
-- Recovery must rebuild these bodies from terminal evidence.
UPDATE public.admin_result_delivery d SET body = NULL
FROM public.admin_effect_attempts a
WHERE a.request_id = d.request_id AND a.agent_id = d.agent_id
  AND a.state = 'pending' AND d.body IS NOT NULL;

-- The legacy sanction writer invokes this pure predicate through the
-- enforcement tables' UUID CHECK constraints.
GRANT EXECUTE ON FUNCTION game_character_is_uuid_v7(uuid) TO oteryn_game_admin_agent;
