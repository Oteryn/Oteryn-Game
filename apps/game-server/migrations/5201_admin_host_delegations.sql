-- ADM-03: one-use authorization of one host transition by an approved ADM-01
-- world.restart or node.drain. The parent request and its approval stay in the
-- effect ledger. The host journal records the consumption.
CREATE TABLE public.admin_host_delegations (
    delegation_id text PRIMARY KEY CHECK (delegation_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    host_node_id text NOT NULL CHECK (host_node_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    approved_verb text NOT NULL CHECK (approved_verb IN ('start', 'stop', 'restart')),
    request_id uuid NOT NULL REFERENCES public.admin_effect_attempts (request_id),
    -- Another transition needs its own approval.
    approval_id text NOT NULL UNIQUE REFERENCES public.admin_effect_approvals (approval_id),
    launch_binding text NOT NULL,
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(channel_id)),
    issued_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX admin_host_delegations_request ON public.admin_host_delegations (request_id);
REVOKE ALL ON public.admin_host_delegations FROM PUBLIC;

-- The ADM-01 agent calls this for its own admitted parent request. False means
-- that the request, its approval or the World assignment does not authorize it.
CREATE FUNCTION public.game_admin_issue_host_delegation(
    p_delegation text, p_host_node text, p_verb text, p_request uuid, p_agent text,
    p_world uuid, p_channel uuid
) RETURNS boolean
LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    v_authority bigint;
    v_envelope jsonb;
    v_binding text;
BEGIN
    SELECT s.revision INTO STRICT v_authority
      FROM public.admin_effect_authority AS s WHERE s.singleton FOR SHARE;
    SELECT t.envelope INTO v_envelope FROM public.admin_effect_attempts AS t
     WHERE t.request_id = p_request AND t.agent_id = p_agent AND t.state <> 'no_effect'
       FOR SHARE;
    IF NOT FOUND OR v_authority = 0
       OR v_envelope ->> 'kind' IS DISTINCT FROM 'command'
       OR v_envelope ->> 'dry_run' IS DISTINCT FROM 'false'
       OR v_envelope ->> 'operation' IS NULL
       OR v_envelope ->> 'operation' NOT IN ('world.restart', 'node.drain')
       OR v_envelope #>> '{target,world_id}' IS DISTINCT FROM p_world::text
       OR public.game_admin_current_effect_approval(v_envelope, v_authority) IS NULL THEN
        RETURN false;
    END IF;
    -- One supervisor serves a Channel. Two assignments name no owning node.
    BEGIN
        SELECT h.launch_binding INTO STRICT v_binding FROM admin_read.host_start_assignments AS h
         WHERE h.world_id = p_world AND h.channel_id = p_channel FOR SHARE;
    EXCEPTION WHEN no_data_found OR too_many_rows THEN
        RETURN false;
    END;
    IF v_envelope #>> '{target,node_id}' IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM public.game_node_registrations AS n
         WHERE n.launch_binding = v_binding
           AND n.node_id::text = v_envelope #>> '{target,node_id}'
    ) THEN
        RETURN false;
    END IF;
    INSERT INTO public.admin_host_delegations (
        delegation_id, host_node_id, approved_verb, request_id, approval_id,
        launch_binding, world_id, channel_id
    ) VALUES (
        p_delegation, p_host_node, p_verb, p_request, v_envelope #>> '{approvals,0,approval_id}',
        v_binding, p_world, p_channel
    ) ON CONFLICT DO NOTHING;
    RETURN FOUND OR EXISTS (
        SELECT 1 FROM public.admin_host_delegations AS d
         WHERE d.delegation_id = p_delegation AND d.host_node_id = p_host_node
           AND d.approved_verb = p_verb AND d.request_id = p_request
           AND d.launch_binding = v_binding AND d.world_id = p_world AND d.channel_id = p_channel
    );
END;
$$;
REVOKE ALL ON FUNCTION public.game_admin_issue_host_delegation(text, text, text, uuid, text, uuid, uuid)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_admin_issue_host_delegation(text, text, text, uuid, text, uuid, uuid)
    TO oteryn_game_admin_agent;

-- Resolve an authorization for the launch currently assigned to the
-- authenticated supervisor. No row after a reassignment, a revocation or an
-- authority change. The supervisor hashes the envelope and checks the expiry.
CREATE FUNCTION admin_read.host_delegation(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid, p_delegation text
) RETURNS TABLE (
    host_node_id text, world_id text, approved_verb text, approval_id text,
    envelope jsonb, expires_at bigint
)
LANGUAGE plpgsql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM admin_read.require_host_start_assignment(p_launch_binding, p_world_id, p_channel_id);
    RETURN QUERY
    SELECT d.host_node_id, d.world_id::text, d.approved_verb, d.approval_id, t.envelope,
           floor(extract(epoch FROM (a.evidence ->> 'approved_at')::timestamptz + interval '30 minutes'))::bigint
      FROM public.admin_host_delegations AS d
      JOIN public.admin_effect_attempts AS t ON t.request_id = d.request_id AND t.state <> 'no_effect'
      JOIN public.admin_effect_approvals AS a ON a.approval_id = d.approval_id AND NOT a.revoked
      JOIN public.admin_effect_authority AS s
        ON s.singleton AND s.revision = (a.evidence ->> 'authority_revision')::bigint
     WHERE d.delegation_id = p_delegation AND d.launch_binding = p_launch_binding
       AND d.world_id = p_world_id AND d.channel_id = p_channel_id;
END;
$$;
REVOKE ALL ON FUNCTION admin_read.host_delegation(text, uuid, uuid, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.host_delegation(text, uuid, uuid, text) TO oteryn_game_host_supervisor;
