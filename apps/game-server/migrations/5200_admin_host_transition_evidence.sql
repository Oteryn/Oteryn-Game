-- ADM-03: evidence that authorizes a host stop, and the launch that follows it.
-- One row binds the committed node.drain and world.save_now receipts to the
-- incarnation, ownership generation and closed admission revision they cover.
CREATE TABLE public.admin_host_drain_receipts (
    receipt_digest text PRIMARY KEY CHECK (receipt_digest ~ '^[0-9a-f]{64}$'),
    world_id uuid NOT NULL REFERENCES public.admin_world_admission (world_id),
    channel_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(channel_id)),
    node_id uuid NOT NULL REFERENCES public.game_node_registrations (node_id),
    registration_revision numeric(20, 0) NOT NULL,
    ownership_generation numeric(20, 0) NOT NULL,
    admission_revision uuid NOT NULL,
    drain_operation_id uuid NOT NULL UNIQUE REFERENCES public.admin_node_receipts (operation_id),
    save_operation_id uuid NOT NULL REFERENCES public.admin_node_receipts (operation_id),
    saved_revision uuid NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX admin_host_drain_receipts_world ON public.admin_host_drain_receipts (world_id);
CREATE INDEX admin_host_drain_receipts_node ON public.admin_host_drain_receipts (node_id);
CREATE INDEX admin_host_drain_receipts_save ON public.admin_host_drain_receipts (save_operation_id);
CREATE INDEX game_node_bootstrap_authorizations_supersedes
    ON public.game_node_bootstrap_authorizations (supersedes_node_id)
    WHERE supersedes_node_id IS NOT NULL;
REVOKE ALL ON public.admin_host_drain_receipts FROM PUBLIC;

-- The owning runtime calls this after both effects committed. NULL means the
-- evidence is incomplete or no longer current. The drain and the save must
-- follow the closing of the current admission revision. The digest is
-- deterministic, so a retry returns the same receipt. One drain has one receipt.
CREATE FUNCTION public.game_admin_issue_host_drain_receipt(
    p_world uuid, p_channel uuid, p_drain_operation uuid, p_save_operation uuid
) RETURNS text
LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    v_admission uuid;
    v_node uuid;
    v_registration numeric(20, 0);
    v_generation numeric(20, 0);
    v_saved uuid;
    v_digest text;
BEGIN
    SELECT a.revision INTO v_admission FROM public.admin_world_admission AS a WHERE a.world_id = p_world;
    IF NOT FOUND
       OR public.game_lock_world_drain_population_v1(p_world, v_admission) <> 'empty' THEN
        RETURN NULL;
    END IF;
    SELECT s.holder_node_id, s.holder_registration_revision, s.ownership_generation
      INTO v_node, v_registration, v_generation
      FROM public.game_runtime_scope_assignments AS s
      JOIN public.game_node_registrations AS n
        ON n.node_id = s.holder_node_id AND n.registration_revision = s.holder_registration_revision
       AND n.state = 1
     WHERE s.scope_key = '\x01'::bytea || uuid_send(p_world) || uuid_send(p_channel) AND s.state = 1
       FOR SHARE OF s;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    SELECT (saved.receipt #>> '{result,result,save_receipt_id}')::uuid INTO v_saved
      FROM public.admin_node_receipts AS drained
      JOIN public.admin_effect_attempts AS drain
        ON drain.operation_id = drained.operation_id AND drain.request_id = drained.request_id
      CROSS JOIN public.admin_node_receipts AS saved
      JOIN public.admin_effect_attempts AS save
        ON save.operation_id = saved.operation_id AND save.request_id = saved.request_id
     WHERE drained.operation_id = p_drain_operation AND saved.operation_id = p_save_operation
       AND drain.state = 'committed' AND save.state = 'committed'
       AND drain.envelope ->> 'operation' = 'node.drain'
       AND save.envelope ->> 'operation' = 'world.save_now'
       AND drain.envelope ->> 'dry_run' = 'false' AND save.envelope ->> 'dry_run' = 'false'
       AND drain.envelope #>> '{target,world_id}' = p_world::text
       AND save.envelope #>> '{target,world_id}' = p_world::text
       AND drain.envelope #>> '{target,node_id}' = v_node::text
       AND save.envelope #>> '{target,node_id}' = v_node::text
       AND drained.receipt #>> '{result,operation}' = 'node.drain'
       AND drained.receipt #>> '{result,result,admission_closed}' = 'true'
       AND drained.receipt #>> '{result,result,gameplay_sealed}' = 'true'
       AND drained.receipt #>> '{result,result,sessions_remaining}' = '0'
       AND saved.receipt #>> '{result,operation}' = 'world.save_now'
       AND (saved.receipt ->> 'completed_at')::timestamptz >= (drained.receipt ->> 'completed_at')::timestamptz
       AND (saved.receipt #>> '{result,result,saved_at}')::timestamptz
           BETWEEN (drained.receipt ->> 'completed_at')::timestamptz
               AND (saved.receipt ->> 'completed_at')::timestamptz
       AND uuid_extract_timestamp(v_admission) <= (drained.receipt ->> 'completed_at')::timestamptz;
    IF v_saved IS NULL THEN
        RETURN NULL;
    END IF;
    v_digest := encode(sha256(convert_to(jsonb_build_object(
        'contract', 'oteryn.admin-host-drain-receipt.v1',
        'world_id', p_world, 'channel_id', p_channel, 'node_id', v_node,
        'registration_revision', v_registration::text, 'ownership_generation', v_generation::text,
        'admission_revision', v_admission, 'drain_operation_id', p_drain_operation,
        'save_operation_id', p_save_operation, 'saved_revision', v_saved
    )::text, 'UTF8')), 'hex');
    INSERT INTO public.admin_host_drain_receipts (
        receipt_digest, world_id, channel_id, node_id, registration_revision, ownership_generation,
        admission_revision, drain_operation_id, save_operation_id, saved_revision
    ) VALUES (
        v_digest, p_world, p_channel, v_node, v_registration, v_generation,
        v_admission, p_drain_operation, p_save_operation, v_saved
    ) ON CONFLICT DO NOTHING;
    -- Another receipt may already hold this drain.
    RETURN (SELECT r.receipt_digest FROM public.admin_host_drain_receipts AS r
             WHERE r.receipt_digest = v_digest);
END;
$$;
REVOKE ALL ON FUNCTION public.game_admin_issue_host_drain_receipt(uuid, uuid, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_admin_issue_host_drain_receipt(uuid, uuid, uuid, uuid) TO oteryn_game_runtime;

-- Resolve a drain receipt digest only while it is current for the installed
-- launch. p_lock keeps admission closed and the host assignment unchanged
-- until the caller's transaction ends. Scope assignments stay unlocked: the
-- stopping node may release them.
CREATE FUNCTION admin_read.host_drain_evidence(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid, p_receipt_digest text, p_lock boolean
) RETURNS TABLE (
    node_id uuid, registration_revision text, ownership_generation text,
    admission_revision uuid, saved_revision uuid
)
LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF p_lock THEN
        PERFORM 1 FROM admin_read.host_start_assignments AS h
         WHERE h.launch_binding = p_launch_binding FOR SHARE NOWAIT;
        PERFORM 1 FROM public.admin_world_admission AS w WHERE w.world_id = p_world_id FOR SHARE NOWAIT;
    END IF;
    PERFORM admin_read.require_host_start_assignment(p_launch_binding, p_world_id, p_channel_id);
    RETURN QUERY
    SELECT r.node_id, r.registration_revision::text, r.ownership_generation::text,
           r.admission_revision, r.saved_revision
      FROM public.admin_host_drain_receipts AS r
      JOIN public.admin_world_admission AS w
        ON w.world_id = r.world_id AND w.revision = r.admission_revision
       AND w.state IN ('closed', 'maintenance')
      JOIN public.game_runtime_scope_assignments AS s
        ON s.scope_key = '\x01'::bytea || uuid_send(r.world_id) || uuid_send(r.channel_id)
       AND s.state = 1 AND s.holder_node_id = r.node_id
       AND s.holder_registration_revision = r.registration_revision
       AND s.ownership_generation = r.ownership_generation
      JOIN public.game_node_registrations AS n
        ON n.node_id = r.node_id AND n.registration_revision = r.registration_revision
       AND n.state = 1 AND n.launch_binding = p_launch_binding
     WHERE r.receipt_digest = p_receipt_digest
       AND r.world_id = p_world_id AND r.channel_id = p_channel_id
       AND NOT EXISTS (
           SELECT 1 FROM public.game_durability_reconnect_sessions AS live
            WHERE live.world_id = r.world_id AND live.session_state <> 3
       );
END;
$$;

-- The binding assigned to the authenticated supervisor login. It changes only
-- through the owner or through advance_host_start_assignment.
CREATE FUNCTION admin_read.host_assigned_launch(p_world_id uuid, p_channel_id uuid)
RETURNS text
LANGUAGE sql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT a.launch_binding FROM admin_read.host_start_assignments AS a
     WHERE a.login_role = (SELECT oid::regrole FROM pg_catalog.pg_roles WHERE rolname = SESSION_USER)
       AND a.world_id = p_world_id AND a.channel_id = p_channel_id
$$;

-- The next launch is the single unused, unrevoked authorization the owner
-- issued to supersede the incarnation started by the current binding.
CREATE FUNCTION admin_read.host_successor_launch(p_launch_binding text)
RETURNS text
LANGUAGE plpgsql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    v_next text[];
BEGIN
    PERFORM admin_read.require_host_start_assignment(p_launch_binding, NULL, NULL);
    SELECT array_agg(candidate.launch_binding) INTO v_next FROM (
        SELECT next.launch_binding
          FROM public.game_node_bootstrap_authorizations AS used
          JOIN public.game_node_bootstrap_authorizations AS next
            ON next.supersedes_node_id = used.consumed_node_id
         WHERE used.launch_binding = p_launch_binding
           AND next.consumed_node_id IS NULL AND next.host_start_attempt IS NULL
           AND NOT EXISTS (
               SELECT 1 FROM public.game_node_bootstrap_authorization_revocations AS r
                WHERE r.authorization_digest = next.authorization_digest
           )
         LIMIT 2
    ) AS candidate;
    IF cardinality(v_next) = 1 THEN
        RETURN v_next[1];
    END IF;
    RETURN NULL;
END;
$$;

-- Whether registration would accept the authorization staged for the next launch.
-- The caller sends the SHA-256 of the 32 secret bytes, as game_node_register
-- computes it, and never the secret.
CREATE FUNCTION admin_read.host_successor_accepts(
    p_launch_binding text, p_next_binding text, p_authorization_digest bytea
) RETURNS boolean
LANGUAGE plpgsql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    RETURN admin_read.host_successor_launch(p_launch_binding) IS NOT DISTINCT FROM p_next_binding
       AND EXISTS (
           SELECT 1 FROM public.game_node_bootstrap_authorizations AS a
            WHERE a.launch_binding = p_next_binding AND a.authorization_digest = p_authorization_digest
       );
END;
$$;

CREATE FUNCTION admin_read.advance_host_start_assignment(p_launch_binding text, p_next_binding text)
RETURNS boolean
LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM 1 FROM admin_read.host_start_assignments AS a
     WHERE a.launch_binding = p_launch_binding FOR UPDATE NOWAIT;
    IF admin_read.host_successor_launch(p_launch_binding) IS DISTINCT FROM p_next_binding THEN
        RETURN false;
    END IF;
    UPDATE admin_read.host_start_assignments AS a SET launch_binding = p_next_binding
     WHERE a.launch_binding = p_launch_binding
       AND a.login_role = (SELECT oid::regrole FROM pg_catalog.pg_roles WHERE rolname = SESSION_USER);
    RETURN FOUND;
END;
$$;

REVOKE ALL ON FUNCTION admin_read.host_drain_evidence(text, uuid, uuid, text, boolean),
    admin_read.host_assigned_launch(uuid, uuid), admin_read.host_successor_launch(text),
    admin_read.host_successor_accepts(text, text, bytea),
    admin_read.advance_host_start_assignment(text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.host_drain_evidence(text, uuid, uuid, text, boolean),
    admin_read.host_assigned_launch(uuid, uuid), admin_read.host_successor_launch(text),
    admin_read.host_successor_accepts(text, text, bytea),
    admin_read.advance_host_start_assignment(text, text) TO oteryn_game_host_supervisor;
