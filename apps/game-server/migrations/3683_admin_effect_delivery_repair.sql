-- Close or recover outbound ADM deliveries under the existing effect fences.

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
    observed_at timestamptz;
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
    -- Use the same forward clock tolerance as ADM-01 authentication.
    observed_at := clock_timestamp();
    IF expires IS NULL OR p_request->>'issued_at' IS NULL OR observed_at >= expires
        OR (p_request->>'issued_at')::timestamptz > observed_at + interval '30 seconds' THEN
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

CREATE OR REPLACE FUNCTION game_admin_can_publish_attempt(p_request jsonb, p_agent text, p_epoch bigint)
RETURNS boolean LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    -- Without an attempt, the response is a refusal before issuance or a
    -- legacy receipt. In either case an existing journal must match exactly.
    SELECT CASE WHEN EXISTS (
        SELECT FROM public.admin_effect_attempts WHERE request_id = (p_request->>'request_id')::uuid
    ) THEN EXISTS (
        SELECT FROM public.admin_effect_attempts a
        JOIN public.admin_effect_commands c USING (operation_id)
        JOIN public.admin_effect_owners o USING (route)
        WHERE a.request_id = (p_request->>'request_id')::uuid AND a.envelope = p_request
          AND a.agent_id = p_agent AND a.owner_epoch = p_epoch
          AND a.state IN ('committed', 'no_effect')
          AND o.agent_id = p_agent AND o.owner_epoch = p_epoch
    ) ELSE NOT EXISTS (
        SELECT FROM public.admin_result_delivery
        WHERE agent_id = p_agent AND request_id = (p_request->>'request_id')::uuid
          AND request IS DISTINCT FROM p_request
    ) END
$$;

-- Older agents could pin a body before checking the attempt. Recover the
-- corresponding delivery from terminal evidence once it is safe to post.
UPDATE public.admin_result_delivery d SET body = NULL
FROM public.admin_effect_attempts a
WHERE d.agent_id = a.agent_id AND d.request_id = a.request_id AND d.request = a.envelope
  AND a.state = 'pending' AND d.body IS NOT NULL;
