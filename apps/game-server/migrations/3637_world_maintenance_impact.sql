-- GPO-1 preview input. One MVCC snapshot supplies the assignment, Game
-- admission policy, readiness publication and Channel-attributed population.
CREATE FUNCTION public.game_maintenance_channel_impact_v1(
    p_world_id uuid,
    p_channel_id uuid,
    p_node_id uuid,
    p_registration_revision numeric,
    p_scope_ownership_generation numeric
) RETURNS jsonb
LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_scope_key bytea;
    v_admission_state text;
    v_admission_revision uuid;
    v_ready boolean;
    v_publication_revision numeric;
    v_active integer;
    v_reconnecting integer;
BEGIN
    IF NOT public.game_node_is_uuid_v7(p_world_id)
        OR NOT public.game_node_is_uuid_v7(p_channel_id)
        OR NOT public.game_node_is_uuid_v7(p_node_id)
        OR p_registration_revision IS NULL
        OR p_registration_revision NOT BETWEEN 1 AND 18446744073709551615
        OR p_registration_revision <> trunc(p_registration_revision)
        OR p_scope_ownership_generation IS NULL
        OR p_scope_ownership_generation NOT BETWEEN 1 AND 18446744073709551615
        OR p_scope_ownership_generation <> trunc(p_scope_ownership_generation)
    THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_INVALID_PARAMS');
    END IF;

    v_scope_key := public.game_admin_session_assignment_key(p_world_id, p_channel_id, NULL, NULL);
    IF NOT public.game_node_registration_observation_valid()
        OR NOT public.game_runtime_scope_assignment_observation_valid(v_scope_key)
    THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_TARGET_UNAVAILABLE');
    END IF;

    SELECT coalesce(w.state, 'open'), w.revision, g.ready, g.publication_revision
      INTO v_admission_state, v_admission_revision, v_ready, v_publication_revision
    FROM public.game_runtime_scope_assignments a
    JOIN public.game_node_registrations n
        ON n.node_id = a.holder_node_id
        AND n.registration_revision = a.holder_registration_revision
        AND n.state = 1
        AND NOT EXISTS (
            SELECT 1 FROM public.game_node_registration_endings e WHERE e.node_id = n.node_id
        )
    LEFT JOIN public.game_durability_admission_runtime_guards g
        ON g.scope_key = a.scope_key AND g.ownership_generation = a.ownership_generation
    LEFT JOIN public.admin_world_admission w ON w.world_id = a.world_id
    WHERE a.scope_key = v_scope_key AND a.scope_kind = 1 AND a.state = 1
      AND a.world_id = p_world_id AND a.channel_id = p_channel_id
      AND a.holder_node_id = p_node_id AND a.holder_registration_revision = p_registration_revision
      AND a.ownership_generation = p_scope_ownership_generation;
    IF NOT FOUND THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_TARGET_UNAVAILABLE');
    END IF;

    -- Use the Channel capacity attribution and index. Old-generation or
    -- security-revoked residents can still be awaiting terminal cleanup.
    SELECT count(*) FILTER (WHERE session_state = 2), count(*) FILTER (WHERE session_state = 1)
      INTO v_active, v_reconnecting
    FROM (
        SELECT session_state
        FROM public.game_durability_reconnect_sessions
        WHERE world_id = p_world_id AND session_state IN (1, 2)
          AND coalesce(runtime_scope_channel_id, origin_channel_id) = p_channel_id
        LIMIT 10001
    ) residents;
    IF v_active + v_reconnecting > 10000 THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_LIMIT_EXCEEDED');
    END IF;

    RETURN jsonb_build_object(
        'outcome', 'snapshot',
        'scope', jsonb_build_object(
            'world_id', p_world_id, 'channel_id', p_channel_id, 'node_id', p_node_id,
            'registration_revision', trunc(p_registration_revision)::text,
            'scope_ownership_generation', trunc(p_scope_ownership_generation)::text
        ),
        'game_admission', jsonb_build_object('state', v_admission_state, 'revision', v_admission_revision),
        'runtime', CASE WHEN v_publication_revision IS NOT NULL THEN jsonb_build_object(
            'ready', v_ready, 'publication_revision', v_publication_revision::text
        ) END,
        'resident_sessions', jsonb_build_object('active', v_active, 'reconnecting', v_reconnecting)
    );
END;
$$;

-- Game deployments opt in by granting only the Game Runtime Operations role.
-- The ADM agent and Platform have no execution grant.
REVOKE ALL ON FUNCTION public.game_maintenance_channel_impact_v1(uuid, uuid, uuid, numeric, numeric)
    FROM PUBLIC;

-- Game control provisions World-scoped windows independently of a staff
-- request. An ID keeps its original scope and bounds even after cancellation.
CREATE TABLE public.admin_maintenance_windows (
    window_id uuid PRIMARY KEY CHECK (public.game_node_is_uuid_v7(window_id)),
    world_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(world_id)),
    starts_at timestamptz NOT NULL CHECK (isfinite(starts_at)),
    ends_at timestamptz NOT NULL CHECK (isfinite(ends_at) AND ends_at > starts_at),
    cancelled_at timestamptz
);
REVOKE ALL ON public.admin_maintenance_windows FROM PUBLIC;

CREATE FUNCTION public.game_register_maintenance_window_v1(
    p_window_id uuid, p_world_id uuid, p_starts_at timestamptz, p_ends_at timestamptz
) RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    IF NOT public.game_node_is_uuid_v7(p_window_id)
        OR NOT public.game_node_is_uuid_v7(p_world_id)
        OR NOT coalesce(isfinite(p_starts_at) AND isfinite(p_ends_at)
                        AND p_starts_at < p_ends_at, false)
    THEN
        RETURN 'invalid';
    END IF;

    INSERT INTO public.admin_maintenance_windows (window_id, world_id, starts_at, ends_at)
    VALUES (p_window_id, p_world_id, p_starts_at, p_ends_at)
    ON CONFLICT (window_id) DO NOTHING;
    IF FOUND THEN
        RETURN 'created';
    END IF;

    IF EXISTS (
        SELECT 1 FROM public.admin_maintenance_windows w
        WHERE w.window_id = p_window_id AND w.world_id = p_world_id
          AND w.starts_at = p_starts_at AND w.ends_at = p_ends_at
    ) THEN
        RETURN 'retained';
    END IF;
    RETURN 'conflict';
END;
$$;

CREATE FUNCTION public.game_cancel_maintenance_window_v1(p_window_id uuid, p_world_id uuid)
RETURNS timestamptz
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_cancelled_at timestamptz;
BEGIN
    UPDATE public.admin_maintenance_windows w SET cancelled_at = clock_timestamp()
    WHERE w.window_id = p_window_id AND w.world_id = p_world_id AND w.cancelled_at IS NULL
    RETURNING w.cancelled_at INTO v_cancelled_at;
    IF NOT FOUND THEN
        SELECT w.cancelled_at INTO v_cancelled_at
        FROM public.admin_maintenance_windows w
        WHERE w.window_id = p_window_id AND w.world_id = p_world_id;
    END IF;
    RETURN v_cancelled_at;
END;
$$;

-- A preview can plan inside a future window. It observes the window in its
-- own snapshot and takes no locks that can delay cancellation.
CREATE FUNCTION public.game_read_maintenance_window_v1(p_window_id uuid, p_world_id uuid)
RETURNS TABLE (starts_at timestamptz, ends_at timestamptz)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT w.starts_at, w.ends_at FROM public.admin_maintenance_windows w
    WHERE w.window_id = p_window_id AND w.world_id = p_world_id
      AND w.cancelled_at IS NULL AND statement_timestamp() < w.ends_at
$$;

-- Admission takes this lock in the effect transaction and keeps it through
-- commit. Return the deadline for the caller's commit-time expiry check.
CREATE FUNCTION public.game_lock_maintenance_window_v1(p_window_id uuid, p_world_id uuid)
RETURNS TABLE (starts_at timestamptz, ends_at timestamptz)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_window record;
    v_now timestamptz;
BEGIN
    v_now := clock_timestamp();
    SELECT w.starts_at, w.ends_at INTO v_window
    FROM public.admin_maintenance_windows w
    WHERE w.window_id = p_window_id AND w.world_id = p_world_id AND w.cancelled_at IS NULL
      AND w.starts_at <= v_now AND v_now < w.ends_at
    FOR SHARE;
    IF NOT FOUND THEN
        RETURN;
    END IF;

    v_now := clock_timestamp();
    IF v_window.starts_at <= v_now AND v_now < v_window.ends_at THEN
        RETURN QUERY SELECT v_window.starts_at, v_window.ends_at;
    END IF;
END;
$$;

REVOKE ALL ON FUNCTION
    public.game_register_maintenance_window_v1(uuid, uuid, timestamptz, timestamptz),
    public.game_cancel_maintenance_window_v1(uuid, uuid),
    public.game_read_maintenance_window_v1(uuid, uuid),
    public.game_lock_maintenance_window_v1(uuid, uuid)
    FROM PUBLIC;

-- Preview inputs for the complete selected cohort. Every Channel observation
-- is resolved by the existing durable owner in the same statement snapshot.
CREATE FUNCTION public.game_maintenance_scope_impact_v1(
    p_window_id uuid, p_world_id uuid, p_node_id uuid
) RETURNS jsonb
LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_window record;
    v_channel record;
    v_impact jsonb;
    v_channels jsonb := '[]'::jsonb;
BEGIN
    IF NOT public.game_node_is_uuid_v7(p_window_id)
        OR NOT public.game_node_is_uuid_v7(p_world_id)
        OR (p_node_id IS NOT NULL AND NOT public.game_node_is_uuid_v7(p_node_id))
    THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_INVALID_PARAMS');
    END IF;

    SELECT * INTO v_window
    FROM public.game_read_maintenance_window_v1(p_window_id, p_world_id);
    IF NOT FOUND THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_PRECONDITION_FAILED');
    END IF;

    -- The shared Game effect authority can bind at most 64 targets.
    FOR v_channel IN
        SELECT a.channel_id, a.holder_node_id, a.holder_registration_revision, a.ownership_generation
        FROM public.game_runtime_scope_assignments a
        WHERE a.world_id = p_world_id AND a.scope_kind = 1 AND a.state = 1
          AND (p_node_id IS NULL OR a.holder_node_id = p_node_id)
        ORDER BY a.channel_id LIMIT 65
    LOOP
        IF jsonb_array_length(v_channels) = 64 THEN
            RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_LIMIT_EXCEEDED');
        END IF;
        v_impact := public.game_maintenance_channel_impact_v1(
            p_world_id, v_channel.channel_id, v_channel.holder_node_id,
            v_channel.holder_registration_revision, v_channel.ownership_generation
        );
        IF v_impact->>'outcome' IS DISTINCT FROM 'snapshot' THEN
            RETURN v_impact;
        END IF;
        v_channels := v_channels || jsonb_build_array(v_impact);
    END LOOP;

    IF jsonb_array_length(v_channels) = 0 THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_TARGET_UNAVAILABLE');
    END IF;

    RETURN jsonb_build_object(
        'outcome', 'snapshot',
        'world_id', p_world_id,
        'node_id', p_node_id,
        'window', jsonb_build_object(
            'window_id', p_window_id,
            'starts_at_unix_us', (extract(epoch FROM v_window.starts_at) * 1000000)::numeric(30, 0)::text,
            'ends_at_unix_us', (extract(epoch FROM v_window.ends_at) * 1000000)::numeric(30, 0)::text
        ),
        'channels', v_channels
    );
END;
$$;

REVOKE ALL ON FUNCTION public.game_maintenance_scope_impact_v1(uuid, uuid, uuid) FROM PUBLIC;

CREATE TABLE public.admin_maintenance_jobs (
    job_id uuid PRIMARY KEY,
    admission_request_id uuid NOT NULL UNIQUE,
    operation_id uuid NOT NULL UNIQUE,
    window_id uuid NOT NULL REFERENCES public.admin_maintenance_windows (window_id),
    world_id uuid NOT NULL,
    deadline timestamptz NOT NULL,
    plan_digest text NOT NULL CHECK (plan_digest ~ '^[A-Za-z0-9_-]{43}$'),
    plan jsonb NOT NULL CHECK (jsonb_typeof(plan) = 'object'),
    admitted_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX admin_maintenance_jobs_window ON public.admin_maintenance_jobs (window_id);

-- Freeze only the Game-owned topology evidence used by the admission plan.
-- The enclosing node transaction already holds the admission-relation fence.
CREATE FUNCTION public.game_lock_maintenance_topology_v1()
RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    LOCK TABLE public.game_runtime_scope_assignments,
        public.game_durability_admission_runtime_guards IN SHARE MODE NOWAIT;
END;
$$;

CREATE FUNCTION public.game_maintenance_job_commit_v1()
RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    IF clock_timestamp() >= NEW.deadline THEN
        RAISE EXCEPTION USING ERRCODE = 'AD001', MESSAGE = 'Game maintenance window elapsed';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM public.admin_node_receipts n
        JOIN public.admin_effect_attempts a USING (request_id, operation_id)
        WHERE n.request_id = NEW.admission_request_id AND n.operation_id = NEW.operation_id
          AND a.state = 'committed' AND a.receipt = n.receipt
          AND n.receipt #>> '{result,operation}' = 'world.maintenance.control'
          AND n.receipt #>> '{result,result,kind}' = 'admitted'
          AND n.receipt #>> '{result,result,maintenance_job_id}' = NEW.job_id::text
          AND n.receipt #>> '{result,result,plan_digest}' = NEW.plan_digest
          AND n.receipt #>> '{result,result,world_id}' = NEW.world_id::text
          AND n.receipt #>> '{result,result,node_id}' = NEW.plan->>'node_id'
          AND n.receipt #> '{result,result,window}' = NEW.plan->'window'
    ) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Game maintenance job requires matching durable receipt';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM public.admin_effect_attempts a
        CROSS JOIN public.admin_effect_authority snapshot
        WHERE a.request_id = NEW.admission_request_id AND snapshot.singleton
          AND public.game_admin_current_effect_approval(a.envelope, snapshot.revision) IS NOT NULL
    ) THEN
        RAISE EXCEPTION USING ERRCODE = 'AD001', MESSAGE = 'Game maintenance approval elapsed';
    END IF;
    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER admin_maintenance_job_commit
AFTER INSERT ON public.admin_maintenance_jobs DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW EXECUTE FUNCTION public.game_maintenance_job_commit_v1();

REVOKE ALL ON public.admin_maintenance_jobs FROM PUBLIC;
REVOKE ALL ON FUNCTION public.game_lock_maintenance_topology_v1(),
    public.game_maintenance_job_commit_v1() FROM PUBLIC;

-- The node has already authenticated the envelope and reconstructed the
-- preview under its topology and admission locks. This durable owner also
-- compares the retained plan so a receipt cannot admit a different job.
CREATE FUNCTION public.game_admit_maintenance_job_v1(
    p_request jsonb, p_targets jsonb, p_plan jsonb, p_plan_digest text
) RETURNS TABLE (status text, job_id uuid)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_deadline timestamptz;
    v_authority text;
    v_job_id uuid;
    v_targets jsonb;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'world.maintenance.control'
        OR p_request->>'risk_class' IS DISTINCT FROM 'R4'
        OR p_request->>'dry_run' IS DISTINCT FROM 'false'
        OR p_request #>> '{target,world_id}' IS DISTINCT FROM p_plan->>'world_id'
        OR (p_request #>> '{target,node_id}' IS NOT NULL
            AND p_request #>> '{target,node_id}' IS DISTINCT FROM p_plan->>'node_id')
        OR p_request #>> '{params,action}' IS DISTINCT FROM p_plan->>'action'
        OR p_request #>> '{params,maintenance_window_id}' IS DISTINCT FROM p_plan #>> '{window,window_id}'
        OR jsonb_typeof(p_plan->'channels') IS DISTINCT FROM 'array'
        OR jsonb_typeof(p_plan->'stages') IS DISTINCT FROM 'array'
        OR jsonb_array_length(p_plan->'stages') = 0
    THEN
        RETURN QUERY SELECT 'ADM_INVALID_PARAMS'::text, NULL::uuid;
        RETURN;
    END IF;

    SELECT jsonb_build_array(p_request->'target') || coalesce(jsonb_agg(
        (p_request->'target') || jsonb_build_object(
            'node_id', c.channel->'node_id', 'channel_id', c.channel->'channel_id'
        ) ORDER BY c.position
    ), '[]'::jsonb) INTO v_targets
    FROM jsonb_array_elements(p_plan->'channels') WITH ORDINALITY AS c(channel, position);
    IF p_targets IS DISTINCT FROM v_targets THEN
        RETURN QUERY SELECT 'ADM_FORBIDDEN'::text, NULL::uuid;
        RETURN;
    END IF;

    -- Multi-permission plans require the shared stage-authorization profile.
    IF EXISTS (
        SELECT 1 FROM jsonb_array_elements(p_plan->'stages') AS stage
        WHERE stage->>'permission' IS DISTINCT FROM p_request #>> '{actor,permission}'
    ) THEN
        RETURN QUERY SELECT 'ADM_FORBIDDEN'::text, NULL::uuid;
        RETURN;
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM public.admin_effect_previews p
        WHERE p.preview_digest = p_request #>> '{params,preview_digest}'
          AND p.preview #> '{impact,plan}' = p_plan
          AND p.valid_until > clock_timestamp()
    ) THEN
        RETURN QUERY SELECT 'ADM_PREVIEW_STALE'::text, NULL::uuid;
        RETURN;
    END IF;

    SELECT ends_at INTO v_deadline FROM public.game_lock_maintenance_window_v1(
        (p_plan #>> '{window,window_id}')::uuid, (p_plan->>'world_id')::uuid);
    IF NOT FOUND THEN
        RETURN QUERY SELECT 'ADM_PRECONDITION_FAILED'::text, NULL::uuid;
        RETURN;
    END IF;

    v_authority := public.game_admin_authorize_effect(p_request, v_targets, true);
    IF v_authority IS DISTINCT FROM 'authorized' THEN
        RETURN QUERY SELECT
            CASE WHEN v_authority = 'expired' THEN 'ADM_EXPIRED' ELSE 'ADM_FORBIDDEN' END,
            NULL::uuid;
        RETURN;
    END IF;

    INSERT INTO public.admin_maintenance_jobs AS job
        (job_id, admission_request_id, operation_id, window_id, world_id, deadline, plan_digest, plan)
    VALUES (
        uuidv7(), (p_request->>'request_id')::uuid, (p_request->>'admin_operation_id')::uuid,
        (p_plan #>> '{window,window_id}')::uuid, (p_plan->>'world_id')::uuid,
        v_deadline, p_plan_digest, p_plan
    )
    RETURNING job.job_id INTO v_job_id;
    RETURN QUERY SELECT 'admitted'::text, v_job_id;
END;
$$;

REVOKE ALL ON FUNCTION public.game_admit_maintenance_job_v1(jsonb, jsonb, jsonb, text) FROM PUBLIC;

-- Hold the same session-admission fence used by the shared World admission
-- effect. Only the expected closed revision can furnish population evidence.
CREATE FUNCTION public.game_lock_world_drain_population_v1(
    p_world_id uuid, p_admission_revision uuid
) RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    LOCK TABLE public.game_durability_admission_account_guards,
        public.game_durability_admission_character_guards,
        public.game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT;
    PERFORM 1 FROM public.admin_world_admission a
    WHERE a.world_id = p_world_id AND a.revision = p_admission_revision
      AND a.state IN ('closed', 'maintenance')
    FOR SHARE;
    IF NOT FOUND THEN
        RETURN 'admission_changed';
    END IF;
    IF EXISTS (
        SELECT 1 FROM public.game_durability_reconnect_sessions s
        WHERE s.world_id = p_world_id AND s.session_state <> 3
    ) THEN
        RETURN 'sessions_pending';
    END IF;
    RETURN 'empty';
END;
$$;

-- Admission and deferred receipts are separate committed evidence. Only
-- include stage receipts attached to this exact parent admission request.
CREATE FUNCTION public.game_read_maintenance_job_v1(p_world_id uuid, p_job_id uuid)
RETURNS TABLE (
    job_id uuid, admitted_at timestamptz, deadline timestamptz,
    plan_digest text, plan jsonb, stage_receipts jsonb
)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT j.job_id, j.admitted_at, j.deadline, j.plan_digest, j.plan,
        coalesce((
            SELECT jsonb_agg(jsonb_build_object(
                'stage_id', stage.stage_id, 'position', stage.position,
                'outcome', decision.state, 'receipt', decision.receipt
            ) ORDER BY stage.position, decision.revision)
            FROM public.admin_effect_jobs parent
            JOIN public.admin_effect_job_stages stage ON stage.job_id = parent.job_id
            JOIN LATERAL (
                SELECT d.state, d.receipt, d.revision
                FROM public.admin_effect_stage_decisions d
                WHERE d.stage_id = stage.stage_id AND d.state IN ('committed', 'refused')
                ORDER BY d.revision DESC LIMIT 1
            ) decision ON true
            WHERE parent.job_id = j.operation_id AND parent.request_id = j.admission_request_id
        ), '[]'::jsonb)
    FROM public.admin_maintenance_jobs j
    WHERE j.world_id = p_world_id AND j.job_id = p_job_id
$$;

REVOKE ALL ON FUNCTION public.game_lock_world_drain_population_v1(uuid, uuid),
    public.game_read_maintenance_job_v1(uuid, uuid) FROM PUBLIC;
