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
