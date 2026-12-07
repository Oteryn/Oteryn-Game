-- ADM-02 offline emergency authority. Provision membership only for the
-- authenticated control login used by the root ops CLI.
-- Lock the admission and assignment relations before proving that no node
-- holds the World. The caller keeps these locks until its transaction ends.
CREATE FUNCTION game_admin_offline_lock_world(p_world uuid)
RETURNS void
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    IF NOT pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE') THEN
        RAISE EXCEPTION 'offline World custody requires the offline role' USING ERRCODE = '42501';
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended('admin-world:' || p_world::text, 0)) THEN
        RAISE EXCEPTION 'world maintenance is busy' USING ERRCODE = '55P03';
    END IF;
    -- Match ADMISSION_RELATIONS_LOCK in the admission owner, including order.
    LOCK TABLE public.game_durability_admission_account_guards,
               public.game_durability_admission_character_guards,
               public.game_durability_admission_guard_history,
               public.game_durability_admission_lifecycle_receipts,
               public.game_durability_admission_runtime_guards,
               public.game_durability_admission_signing_trust_guards,
               public.game_durability_control_loss_continuity,
               public.game_durability_executor_custody,
               public.game_durability_fresh_admission_receipts,
               public.game_durability_reconnect_attempts,
               public.game_durability_reconnect_pending_commands,
               public.game_durability_reconnect_sessions,
               public.game_durability_recovery_grant_consumptions,
               public.game_durability_session_replacements,
               public.game_durability_session_use_ledgers,
               public.game_durability_session_use_memberships,
               public.game_durability_transport_ref_reservations IN EXCLUSIVE MODE NOWAIT;
    LOCK TABLE public.game_runtime_scope_assignments IN SHARE MODE NOWAIT;
    IF NOT public.game_node_registration_history_valid() THEN
        RAISE EXCEPTION 'invalid registration history' USING ERRCODE = 'OA002';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM public.game_runtime_scope_assignments a
                   WHERE a.world_id = p_world) THEN
        RAISE EXCEPTION 'unknown World' USING ERRCODE = 'OA003';
    END IF;
    IF EXISTS (
        SELECT FROM public.game_runtime_scope_assignments a
        WHERE a.world_id = p_world AND a.state = 1
          AND NOT EXISTS (
              SELECT FROM public.game_node_registrations n
              JOIN public.game_node_registration_endings e USING (node_id)
              WHERE n.node_id = a.holder_node_id
                AND n.registration_revision = a.holder_registration_revision
                AND n.state = e.state AND n.ended_at = e.ended_at
                AND n.superseded_by IS NOT DISTINCT FROM e.superseded_by
                AND e.ending_revision > n.registration_revision
          )
    ) THEN
        RAISE EXCEPTION 'World is held' USING ERRCODE = 'OA004';
    END IF;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_lock_world(uuid) FROM PUBLIC;

-- An offline maintenance request changes the World admission state and
-- records its claim, receipt and ledger together. The login cannot write
-- the admission table directly or supply the effect or receipt.
CREATE FUNCTION game_admin_offline_maintenance(p_canonical_request bytea)
RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
    request jsonb;
    action jsonb;
    target_world uuid;
    operation_id uuid;
    old_state text;
    old_revision text;
    new_state text;
    binding text;
    result jsonb;
    receipt jsonb;
    completed timestamptz;
BEGIN
    IF NOT pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE') THEN
        RAISE EXCEPTION 'offline maintenance requires the offline role' USING ERRCODE = '42501';
    END IF;
    IF p_canonical_request IS NULL OR octet_length(p_canonical_request) > 8192 THEN
        RAISE EXCEPTION 'invalid offline maintenance request' USING ERRCODE = 'OA001';
    END IF;
    request := convert_from(p_canonical_request, 'UTF8')::jsonb;
    action := request->'action';
    IF jsonb_typeof(request) IS DISTINCT FROM 'object'
       OR request - ARRAY['version','operation_id','world_id','operator','reason','action'] <> '{}'::jsonb
       OR request->'version' IS DISTINCT FROM '1'::jsonb
       OR request->>'operator' IS DISTINCT FROM session_user::text
       OR jsonb_typeof(request->'reason') IS DISTINCT FROM 'string'
       OR btrim(request->>'reason') = '' OR octet_length(request->>'reason') > 512
       OR request->>'reason' ~ '[[:cntrl:]]'
       OR jsonb_typeof(action) IS DISTINCT FROM 'object'
       OR action - ARRAY['action','enabled','expected_revision'] <> '{}'::jsonb
       OR action->>'action' IS DISTINCT FROM 'maintenance'
       OR jsonb_typeof(action->'enabled') IS DISTINCT FROM 'boolean'
       OR COALESCE(action->>'expected_revision','') = ''
       OR COALESCE(request->>'world_id','') !~ '^[0-9a-f-]{36}$'
       OR COALESCE(request->>'operation_id','') !~ '^[0-9a-f-]{36}$' THEN
        RAISE EXCEPTION 'invalid offline maintenance request' USING ERRCODE = 'OA001';
    END IF;
    target_world := (request->>'world_id')::uuid;
    operation_id := (request->>'operation_id')::uuid;
    IF target_world::text <> request->>'world_id'
       OR operation_id::text <> request->>'operation_id'
       OR NOT public.game_character_is_uuid_v7(target_world)
       OR NOT public.game_character_is_uuid_v7(operation_id) THEN
        RAISE EXCEPTION 'invalid offline maintenance identifiers' USING ERRCODE = 'OA001';
    END IF;

    PERFORM public.game_admin_offline_lock_world(target_world);

    SELECT a.state, a.revision::text INTO old_state, old_revision
    FROM public.admin_world_admission a WHERE a.world_id = target_world;
    old_state := COALESCE(old_state, 'open');
    IF COALESCE(old_revision, '0') <> action->>'expected_revision' THEN
        RAISE EXCEPTION 'World revision changed' USING ERRCODE = 'OA005';
    END IF;
    IF (action->>'enabled')::boolean THEN
        IF old_state = 'closed' THEN
            RAISE EXCEPTION 'invalid maintenance transition' USING ERRCODE = 'OA006';
        END IF;
        new_state := 'maintenance';
    ELSE
        IF old_state <> 'maintenance' THEN
            RAISE EXCEPTION 'invalid maintenance transition' USING ERRCODE = 'OA006';
        END IF;
        new_state := 'open';
    END IF;

    completed := clock_timestamp();
    binding := rtrim(translate(encode(sha256(p_canonical_request), 'base64'), '+/', '-_'), '=');
    result := jsonb_build_object('operation', 'world.state.set',
        'result', jsonb_build_object('previous_state', old_state, 'state', new_state, 'sessions_kicked', 0));
    receipt := jsonb_build_object('ledger_id', operation_id, 'request_id', operation_id,
        'operation_id', operation_id, 'completed_at',
        to_char(completed AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
        'preview', NULL, 'result', result);

    INSERT INTO public.admin_world_admission AS admission(world_id, state, revision)
    VALUES (target_world, new_state, operation_id)
    ON CONFLICT ON CONSTRAINT admin_world_admission_pkey DO UPDATE
        SET state = excluded.state, revision = excluded.revision;
    INSERT INTO public.admin_command_ledger(
        ledger_id, request_id, admin_operation_id, operation, operation_version, params_digest,
        canonical_request, signer_key_id, admin_id, risk_class, target, status, effects,
        started_at, finished_at, agent_id
    ) VALUES (
        operation_id, operation_id, operation_id, 'world.state.set', 1, binding,
        p_canonical_request, 'oteryn-game-ops', session_user, 'R3',
        jsonb_build_object('world_id', target_world, 'node_id', NULL, 'character_id', NULL, 'account_ref', NULL),
        'succeeded', jsonb_build_array(result), transaction_timestamp(), completed, 'oteryn-game-ops'
    );
    INSERT INTO public.admin_node_receipts(operation_id, request_id, binding, receipt)
    VALUES (operation_id, operation_id, binding, receipt);
    RETURN receipt;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_maintenance(bytea) FROM PUBLIC;

-- Acquire the existing recovery fence without giving the offline login write
-- access to the admission row. The caller compares every field to its seal.
CREATE FUNCTION game_admin_offline_recovery_fence()
RETURNS TABLE (
    authority_scope_id text,
    recovery_generation text,
    recovery_event_id text,
    predecessor_generation text,
    predecessor_digest bytea,
    issued_at text,
    issuer_identity text
)
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    IF NOT pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE') THEN
        RAISE EXCEPTION 'offline recovery fence requires the offline role' USING ERRCODE = '42501';
    END IF;
    PERFORM pg_advisory_xact_lock_shared(hashtextextended('oteryn:character-recovery-admission', 0));
    RETURN QUERY
        SELECT r.authority_scope_id, r.recovery_generation::text, r.recovery_event_id::text,
               r.predecessor_generation::text, r.predecessor_digest, r.issued_at::text, r.issuer_identity
        FROM public.game_character_recovery_admissions r
        ORDER BY r.recovery_generation DESC LIMIT 1 FOR SHARE;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_recovery_fence() FROM PUBLIC;

-- A position repair needs a row lock on its exact Character revision. The
-- login may take the checked lock without gaining any Character root writes.
CREATE FUNCTION game_admin_offline_lock_character(
    p_world uuid, p_character uuid, p_revision numeric, p_lease_generation numeric
)
RETURNS TABLE (town_id integer)
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    IF NOT pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE') THEN
        RAISE EXCEPTION 'offline Character lock requires the offline role' USING ERRCODE = '42501';
    END IF;
    PERFORM public.game_admin_offline_lock_world(p_world);
    RETURN QUERY
        SELECT h.town_id FROM public.game_character_roots r
        LEFT JOIN public.game_character_home_towns h USING (character_id)
        WHERE r.character_id=p_character AND r.world_id=p_world AND r.lifecycle=1
          AND r.character_revision=p_revision
          AND NOT EXISTS (SELECT FROM public.game_durability_reconnect_sessions s
                          WHERE s.character_id=r.character_id AND s.session_state IN (1,2))
          AND EXISTS (SELECT FROM public.game_durability_admission_character_guards g
                      WHERE g.character_id=r.character_id AND g.account_id=r.account_id
                        AND g.world_id=r.world_id AND g.lease_generation=p_lease_generation
                        AND g.holder_game_session_id IS NULL)
          AND NOT EXISTS (SELECT FROM public.game_character_pending_respawns p WHERE p.character_id=r.character_id)
          AND NOT EXISTS (SELECT FROM public.game_character_pending_arrivals p WHERE p.character_id=r.character_id)
          AND NOT EXISTS (SELECT FROM public.game_character_tutorial t WHERE t.character_id=r.character_id AND t.step<>3)
        FOR UPDATE OF r;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_lock_character(uuid,uuid,numeric,numeric) FROM PUBLIC;

-- Cleanup belongs to the transaction that terminalizes this exact session.
CREATE FUNCTION game_admin_offline_release_cleanup(p_session uuid)
RETURNS void
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
    terminal public.game_durability_reconnect_sessions%ROWTYPE;
    party uuid;
BEGIN
    IF NOT pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE') THEN
        RAISE EXCEPTION 'offline release cleanup requires the offline role' USING ERRCODE = '42501';
    END IF;
    SELECT s.* INTO terminal FROM public.game_durability_reconnect_sessions s
    WHERE s.game_session_id=p_session AND s.session_state=3
      AND s.xmin=pg_current_xact_id()::xid AND s.runtime_scope_world_id=s.world_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'no terminal session from this transaction' USING ERRCODE = 'OA005';
    END IF;
    PERFORM public.game_admin_offline_lock_world(terminal.world_id);
    DELETE FROM public.game_svargrond_pit_leases p
    WHERE terminal.runtime_scope_kind=1 AND terminal.runtime_scope_house_key IS NULL
      AND p.game_session_id=p_session AND p.character_id=terminal.character_id
      AND p.world_id=terminal.world_id AND p.channel_id=terminal.runtime_scope_channel_id
      AND p.scope_generation=terminal.scope_ownership_generation;

    PERFORM FROM public.game_character_roots r
    WHERE r.character_id=terminal.character_id AND r.world_id=terminal.world_id FOR SHARE;
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM pg_advisory_xact_lock(45,hashtext(encode(uuid_send(terminal.world_id),'hex')));
    SELECT m.party_id INTO party FROM public.game_party_members m
    JOIN public.game_parties p USING (party_id)
    WHERE m.character_id=terminal.character_id AND p.world_id=terminal.world_id FOR UPDATE OF m;
    IF FOUND THEN
        PERFORM public.game_party_remove_with_succession(party,terminal.character_id);
    END IF;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_release_cleanup(uuid) FROM PUBLIC;

-- Fence only Character bans applied in the checked World by this transaction.
CREATE FUNCTION game_admin_offline_fence_character_ban(
    p_world uuid, p_stream uuid, p_revision bigint, p_account uuid, p_character uuid
)
RETURNS text[] LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    PERFORM public.game_admin_offline_lock_world(p_world);
    IF NOT EXISTS (
        SELECT FROM public.game_platform_enforcement_streams e
        JOIN public.game_character_roots r ON r.character_id=e.character_id AND r.account_id=e.account_id
        WHERE e.sanction_stream_id=p_stream AND e.decision_revision=p_revision
          AND e.profile='BAN_CHARACTER' AND e.admin_origin AND e.state='ACTIVE'
          AND e.account_id=p_account AND e.character_id=p_character AND r.world_id=p_world
          AND e.xmin=pg_current_xact_id()::xid
    ) OR EXISTS (
        SELECT FROM public.game_durability_reconnect_sessions s
        WHERE s.account_id=p_account AND s.character_id=p_character
          AND s.session_state IN (1,2) AND s.world_id<>p_world
    ) THEN
        RAISE EXCEPTION 'offline Character ban has no matching World custody' USING ERRCODE = 'OA005';
    END IF;
    RETURN public.game_admin_enforcement_fence(p_stream,p_revision,p_account,p_character);
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_fence_character_ban(uuid,uuid,bigint,uuid,uuid) FROM PUBLIC;

DO $$
DECLARE
    group_oid oid;
    allowed record;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oteryn_game_offline_admin') THEN
        BEGIN
            CREATE ROLE oteryn_game_offline_admin NOLOGIN NOINHERIT;
        EXCEPTION WHEN duplicate_object OR unique_violation THEN
            NULL;
        END;
    END IF;
    SELECT oid INTO STRICT group_oid FROM pg_roles
    WHERE rolname = 'oteryn_game_offline_admin'
      AND NOT (rolcanlogin OR rolinherit OR rolsuper OR rolbypassrls OR rolcreaterole
               OR rolcreatedb OR rolreplication);
    IF EXISTS (SELECT 1 FROM pg_auth_members WHERE member = group_oid) THEN
        RAISE EXCEPTION 'offline admin group is a member of another role' USING ERRCODE = '42501';
    END IF;
    -- Keep the role's grants aligned with the emergency procedures and the
    -- position, terminal lifecycle, enforcement and ADM receipt writers.
    CREATE TEMP TABLE offline_admin_grants ON COMMIT DROP AS
        SELECT object_name, attribute_name, object_kind, privileges,
               CASE WHEN object_kind='FUNCTION' THEN 'pg_proc'::regclass ELSE 'pg_class'::regclass END AS classid,
               CASE WHEN object_kind='FUNCTION' THEN object_name::regprocedure::oid ELSE object_name::regclass::oid END AS objid,
               COALESCE(attnum, 0) AS objsubid
        FROM (VALUES
            ('admin_command_claims', NULL, 'TABLE', 'INSERT'),
            ('admin_command_ledger', NULL, 'TABLE', 'INSERT'),
            ('game_admin_offline_maintenance(bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_lock_world(uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_activity_handoff_groups', NULL, 'TABLE', 'SELECT'),
            ('game_activity_handoff_participants', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_entries', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_placements', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_returns', NULL, 'TABLE', 'SELECT'),
            ('game_character_last_positions', NULL, 'TABLE', 'INSERT, UPDATE'),
            ('game_character_pending_arrivals', NULL, 'TABLE', 'SELECT'),
            ('game_character_pending_respawns', NULL, 'TABLE', 'SELECT'),
            ('game_character_tutorial', NULL, 'TABLE', 'SELECT'),
            ('game_durability_admission_account_guards', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_durability_admission_character_guards', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_durability_admission_lifecycle_receipts', NULL, 'TABLE', 'INSERT'),
            ('game_durability_fresh_admission_receipts', NULL, 'TABLE', 'SELECT'),
            ('game_durability_reconnect_attempts', NULL, 'TABLE', 'SELECT'),
            ('game_durability_reconnect_sessions', NULL, 'TABLE', 'SELECT'),
            ('game_durability_session_use_ledgers', NULL, 'TABLE', 'SELECT'),
            ('game_durability_session_use_memberships', NULL, 'TABLE', 'SELECT'),
            ('game_durability_transport_ref_reservations', NULL, 'TABLE', 'SELECT'),
            ('game_journal_export_settings', NULL, 'TABLE', 'SELECT'),
            ('game_platform_enforcement_configuration', NULL, 'TABLE', 'SELECT'),
            ('game_platform_enforcement_receipts', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_platform_enforcement_streams', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_admin_offline_recovery_fence()', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_lock_character(uuid,uuid,numeric,numeric)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_release_cleanup(uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_fence_character_ban(uuid,uuid,bigint,uuid,uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_durability_reconnect_attempts', 'state', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'session_state', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'current_transport_ref', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'prepared_attempt_ref', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'boss_achievement_explicit_logout', 'COLUMN', 'UPDATE'),
            ('game_activity_session_origin_valid(uuid,uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_enforcement_generation()', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_enforcement_target(uuid,uuid,uuid[],boolean)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_platform_enforcement_now_ms()', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_security_session_revoked(uuid)', NULL, 'FUNCTION', 'EXECUTE')
        ) AS grants(object_name, attribute_name, object_kind, privileges)
        LEFT JOIN pg_attribute ON attrelid=to_regclass(CASE WHEN object_kind <> 'FUNCTION' THEN object_name END)
                              AND attname=attribute_name AND NOT attisdropped;
    IF EXISTS (
        SELECT 1 FROM pg_shdepend s
        WHERE s.refclassid = 'pg_authid'::regclass AND s.refobjid = group_oid
          AND s.dbid IN (0, (SELECT oid FROM pg_database WHERE datname = current_database()))
          AND NOT (s.deptype = 'a' AND EXISTS (SELECT 1 FROM offline_admin_grants a
                     WHERE (a.classid, a.objid, a.objsubid) = (s.classid, s.objid, s.objsubid)))
        UNION ALL
        SELECT 1 FROM offline_admin_grants g
        LEFT JOIN pg_class c ON g.classid='pg_class'::regclass AND c.oid=g.objid AND g.objsubid=0
        LEFT JOIN pg_attribute t ON g.classid='pg_class'::regclass AND t.attrelid=g.objid AND t.attnum=g.objsubid
        LEFT JOIN pg_proc p ON g.classid='pg_proc'::regclass AND p.oid=g.objid
        CROSS JOIN LATERAL aclexplode(COALESCE(c.relacl,t.attacl,p.proacl)) a
        WHERE a.grantor = group_oid OR (a.grantee = group_oid AND
              (a.is_grantable OR a.privilege_type <> ALL (string_to_array(g.privileges, ', '))))
    ) THEN
        RAISE EXCEPTION 'offline admin group has an unexpected privilege' USING ERRCODE = '42501';
    END IF;
    FOR allowed IN SELECT * FROM offline_admin_grants LOOP
        IF allowed.object_kind = 'COLUMN' THEN
            EXECUTE format('GRANT %s (%I) ON TABLE %I TO oteryn_game_offline_admin',
                           allowed.privileges, allowed.attribute_name, allowed.object_name);
        ELSE
            EXECUTE format('GRANT %s ON %s %s TO oteryn_game_offline_admin',
                           allowed.privileges, allowed.object_kind, allowed.object_name);
        END IF;
    END LOOP;
END $$;

CREATE INDEX IF NOT EXISTS game_runtime_scope_assignments_world_idx ON game_runtime_scope_assignments (world_id);
