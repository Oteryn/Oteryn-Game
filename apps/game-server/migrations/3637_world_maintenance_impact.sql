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
