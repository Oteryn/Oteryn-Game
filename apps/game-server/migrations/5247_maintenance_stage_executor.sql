-- GPO-1: what the node needs to run the stages of an admitted maintenance job. The effects stay
-- with their owners. Nothing here is granted to a role, a deployment opts in.

CREATE INDEX admin_effect_stage_pending ON public.admin_effect_stage_decisions (stage_id)
    WHERE state = 'pending';

-- The stages a node may try now: authorized for the current route owner, with a committed parent
-- and every earlier stage committed. `waiting` is a drain whose World still has sessions; it needs
-- no locks until they are gone, admission changes or its authority ends.
CREATE FUNCTION public.game_maintenance_stages_due_v1(p_world_id uuid, p_node_id uuid)
RETURNS TABLE (
    stage_id text, revision bigint, agent_id text, owner_epoch bigint, operation text,
    action text, window_id text, build_revision text, readiness_ref text,
    first_stage boolean, closed_revision text, expired boolean, waiting boolean
)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT s.stage_id::text, d.revision, d.agent_id, d.owner_epoch, s.stage->>'operation',
        j.plan->>'action', j.window_id::text, j.plan->>'build_revision',
        s.stage #>> '{params,readiness_ref}', s.position = 1, closed.revision, at.expired,
        s.stage->>'operation' = 'world.maintenance.drain' AND NOT at.expired
            AND EXISTS (SELECT 1 FROM public.admin_world_admission a
                WHERE a.world_id = p_world_id AND a.revision::text = closed.revision
                  AND a.state IN ('closed', 'maintenance'))
            AND EXISTS (SELECT 1 FROM public.game_durability_reconnect_sessions r
                WHERE r.world_id = p_world_id AND r.session_state <> 3)
    FROM public.admin_effect_stage_decisions d
    JOIN public.admin_effect_job_stages s ON s.stage_id = d.stage_id
    JOIN public.admin_effect_jobs parent ON parent.job_id = s.job_id
    JOIN public.admin_maintenance_jobs j
        ON j.operation_id = parent.job_id AND j.admission_request_id = parent.request_id
    JOIN public.admin_effect_attempts attempt ON attempt.request_id = parent.request_id
    JOIN public.admin_effect_commands command ON command.operation_id = parent.job_id
    JOIN public.admin_effect_owners owner ON owner.route = command.route
        AND owner.agent_id = d.agent_id AND owner.owner_epoch = d.owner_epoch
    CROSS JOIN LATERAL (
        SELECT clock_timestamp() >= least(d.expires_at, parent.expires_at) AS expired
    ) AS at
    LEFT JOIN LATERAL (
        SELECT done.receipt #>> '{result,admission_revision}' AS revision
        FROM public.admin_effect_job_stages c
        JOIN public.admin_effect_stage_decisions done
            ON done.stage_id = c.stage_id AND done.state = 'committed'
        WHERE c.job_id = s.job_id AND c.stage->>'operation' = 'world.maintenance.close_admission'
    ) AS closed ON true
    WHERE d.state = 'pending' AND attempt.state = 'committed'
      AND j.world_id = p_world_id AND j.plan->>'node_id' = p_node_id::text
      AND NOT EXISTS (
        SELECT 1 FROM public.admin_effect_job_stages prior
        WHERE prior.job_id = s.job_id AND prior.position < s.position
          AND NOT EXISTS (SELECT 1 FROM public.admin_effect_stage_decisions done
                          WHERE done.stage_id = prior.stage_id AND done.state = 'committed'))
    ORDER BY j.admitted_at, s.position
    LIMIT 32
$$;

-- What the plan's scope looks like now. The caller holds the admission fence; this freezes the
-- assignments and runtime guards and the window until its transaction ends. `held` means that the
-- current registration of the node holds every Channel of the World, and they are the planned ones.
CREATE FUNCTION public.game_maintenance_stage_observe_v1(
    p_stage_id uuid, p_registration_revision numeric
) RETURNS TABLE (
    window_open boolean, held boolean, ready boolean, readiness_current boolean,
    runtime_revision text, owner_epoch text
)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_job public.admin_maintenance_jobs;
    v_params jsonb;
    v_window boolean;
BEGIN
    PERFORM public.game_lock_maintenance_topology_v1();
    SELECT j.* INTO STRICT v_job
    FROM public.admin_effect_job_stages s
    JOIN public.admin_maintenance_jobs j ON j.operation_id = s.job_id
    WHERE s.stage_id = p_stage_id;
    SELECT a.envelope->'params' INTO STRICT v_params
    FROM public.admin_effect_attempts a WHERE a.request_id = v_job.admission_request_id;
    PERFORM 1 FROM public.game_lock_maintenance_window_v1(v_job.window_id, v_job.world_id);
    v_window := FOUND;

    RETURN QUERY
    WITH assigned AS (
        SELECT a.channel_id, a.ownership_generation,
            a.holder_node_id::text = v_job.plan->>'node_id'
                AND a.holder_registration_revision = p_registration_revision AS mine,
            g.publication_revision, coalesce(g.ready, false) AS ready, g.decision_identity
        FROM public.game_runtime_scope_assignments a
        LEFT JOIN public.game_durability_admission_runtime_guards g
            ON g.scope_key = public.game_admin_session_assignment_key(a.world_id, a.channel_id, NULL, NULL)
           AND g.ownership_generation = a.ownership_generation
        WHERE a.world_id = v_job.world_id AND a.scope_kind = 1 AND a.state = 1
    ), caller AS (
        -- The Channel whose runtime revision and owner epoch the command named.
        SELECT c.value->>'channel_id' AS channel_id
        FROM jsonb_array_elements(v_job.plan->'channels') AS c(value)
        WHERE c.value->>'runtime_revision' = v_params->>'expected_runtime_revision'
          AND c.value->>'scope_ownership_generation' = v_params->>'expected_owner_epoch'
        ORDER BY 1 LIMIT 1
    )
    SELECT v_window,
        coalesce(bool_and(a.mine), false) AND
            array_agg(a.channel_id::text ORDER BY a.channel_id::text) IS NOT DISTINCT FROM (
                SELECT array_agg(c.value->>'channel_id' ORDER BY c.value->>'channel_id')
                FROM jsonb_array_elements(v_job.plan->'channels') AS c(value)),
        coalesce(bool_and(a.ready), false),
        v_params->>'readiness_ref' IS NULL
            OR coalesce(bool_or(a.ready AND a.decision_identity = v_params->>'readiness_ref'), false),
        max(a.publication_revision::text) FILTER (WHERE a.channel_id::text = caller.channel_id),
        max(a.ownership_generation::text) FILTER (WHERE a.channel_id::text = caller.channel_id)
    FROM assigned a LEFT JOIN caller ON true;
END;
$$;

-- Close a stage the node cannot run. It never records success and never moves a decided stage.
CREATE FUNCTION public.game_maintenance_refuse_stage_v1(
    p_stage_id uuid, p_revision bigint, p_agent text, p_epoch bigint, p_code text
) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    IF p_code IS NULL OR p_code NOT IN ('ADM_PRECONDITION_FAILED', 'ADM_UNKNOWN_OPERATION') THEN
        RETURN false;
    END IF;
    PERFORM 1 FROM public.admin_effect_job_stages s
    JOIN public.admin_effect_commands c ON c.operation_id = s.job_id
    JOIN public.admin_effect_owners o ON o.route = c.route
        AND o.agent_id = p_agent AND o.owner_epoch = p_epoch
    WHERE s.stage_id = p_stage_id AND s.stage->>'operation' LIKE 'world.maintenance.%'
    FOR UPDATE OF s;
    IF NOT FOUND THEN
        RETURN false;
    END IF;
    UPDATE public.admin_effect_stage_decisions SET state = 'refused', receipt = jsonb_build_object(
        'stage_id', p_stage_id, 'authorization_revision', p_revision, 'code', p_code,
        'ledger_id', gen_random_uuid(), 'completed_at', clock_timestamp())
    WHERE stage_id = p_stage_id AND revision = p_revision AND state = 'pending'
      AND authorized_xact IS NULL AND agent_id = p_agent AND owner_epoch = p_epoch;
    RETURN FOUND;
END;
$$;

REVOKE ALL ON FUNCTION public.game_maintenance_stages_due_v1(uuid, uuid),
    public.game_maintenance_stage_observe_v1(uuid, numeric),
    public.game_maintenance_refuse_stage_v1(uuid, bigint, text, bigint, text) FROM PUBLIC;
