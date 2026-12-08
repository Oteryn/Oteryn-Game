-- The database owner provisions one private worker login per retained actor.
-- Provision this database only after draining the previous offline backends.
DO $$
BEGIN
    IF EXISTS (
        SELECT FROM pg_stat_activity a
        JOIN pg_roles r ON r.oid=a.usesysid
        WHERE a.datname=current_database() AND a.pid<>pg_backend_pid()
          AND NOT r.rolsuper AND pg_has_role(r.oid,'oteryn_game_offline_admin','MEMBER')
    ) OR EXISTS (
        SELECT FROM pg_prepared_xacts x
        JOIN pg_roles r ON r.rolname=x.owner
        WHERE x.database=current_database() AND NOT r.rolsuper
          AND pg_has_role(r.oid,'oteryn_game_offline_admin','MEMBER')
    ) THEN
        RAISE EXCEPTION 'drain legacy offline backends before executor cutover'
            USING ERRCODE='55006';
    END IF;
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname='oteryn_game_offline_executor') THEN
        BEGIN
            CREATE ROLE oteryn_game_offline_executor NOLOGIN NOINHERIT;
        EXCEPTION WHEN duplicate_object OR unique_violation THEN
            NULL;
        END;
    END IF;
    IF NOT EXISTS (
        SELECT FROM pg_roles WHERE rolname='oteryn_game_offline_executor'
        AND NOT (rolcanlogin OR rolinherit OR rolsuper OR rolbypassrls OR rolcreaterole
                 OR rolcreatedb OR rolreplication)
    ) OR EXISTS (
        SELECT FROM pg_auth_members m JOIN pg_roles r ON r.oid=m.member
        WHERE r.rolname='oteryn_game_offline_executor'
    ) THEN
        RAISE EXCEPTION 'invalid offline executor group' USING ERRCODE='42501';
    END IF;
END $$;

CREATE TABLE IF NOT EXISTS public.game_admin_offline_executor_actors (
    executor_login oid PRIMARY KEY,
    deployment text NOT NULL CHECK (
        deployment ~ '^(test|staging):[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'
    ),
    actor name NOT NULL
);
REVOKE ALL ON TABLE public.game_admin_offline_executor_actors FROM PUBLIC;

-- Lock this single row before deciding an operation. A surviving backend
-- keeps the slot unavailable across a worker restart until PostgreSQL ends
-- its transaction.
CREATE TABLE IF NOT EXISTS public.game_admin_offline_executor_slot (
    singleton boolean PRIMARY KEY CHECK (singleton),
    owner_xact xid8
);
REVOKE ALL ON TABLE public.game_admin_offline_executor_slot FROM PUBLIC;
INSERT INTO public.game_admin_offline_executor_slot (singleton) VALUES (true)
    ON CONFLICT DO NOTHING;

CREATE OR REPLACE FUNCTION public.game_admin_offline_lock_executor_slot()
RETURNS void LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    PERFORM FROM public.game_admin_offline_executor_slot WHERE singleton FOR UPDATE NOWAIT;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'offline executor slot missing' USING ERRCODE='OA002';
    END IF;
    UPDATE public.game_admin_offline_executor_slot
       SET owner_xact=pg_current_xact_id() WHERE singleton;
    PERFORM public.game_admin_offline_bound_transaction();
END
$$;
REVOKE ALL ON FUNCTION public.game_admin_offline_lock_executor_slot() FROM PUBLIC;

-- The worker arms the timer before BEGIN and owns the connection through
-- transaction end. The SQL guard can check the effective cap only.
CREATE OR REPLACE FUNCTION public.game_admin_offline_bound_transaction()
RETURNS void LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF (SELECT setting::integer FROM pg_settings WHERE name='transaction_timeout')
       NOT BETWEEN 1 AND 1000
       OR NOT EXISTS (
           SELECT FROM public.game_admin_offline_executor_slot
           WHERE singleton AND owner_xact=pg_current_xact_id_if_assigned()
       ) THEN
        RAISE EXCEPTION 'offline executor requires a bounded transaction' USING ERRCODE='42501';
    END IF;
END
$$;

CREATE OR REPLACE FUNCTION public.game_admin_offline_request(p_request bytea)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb;
BEGIN
    IF NOT pg_has_role(session_user,'oteryn_game_offline_executor','USAGE')
       OR (NOT (SELECT rol.rolsuper FROM pg_roles rol WHERE rol.rolname=session_user)
           AND (pg_has_role(session_user,'oteryn_game_control','MEMBER')
                OR pg_has_role(session_user,'oteryn_game_runtime','MEMBER'))) THEN
        RAISE EXCEPTION 'offline operation requires a dedicated executor login' USING ERRCODE='42501';
    END IF;
    IF p_request IS NULL OR octet_length(p_request)>8192 THEN
        RAISE EXCEPTION 'invalid offline request' USING ERRCODE='OA001';
    END IF;
    request := convert_from(p_request,'UTF8')::jsonb;
    IF jsonb_typeof(request) IS DISTINCT FROM 'object'
       OR request-ARRAY['version','operation_id','world_id','operator','reason','action','deployment'] <> '{}'::jsonb
       OR request->'version' IS DISTINCT FROM '1'::jsonb
       OR jsonb_typeof(request->'reason') IS DISTINCT FROM 'string'
       OR btrim(request->>'reason')=''
       OR octet_length(request->>'reason')>512
       OR request->>'reason' ~ '[[:cntrl:]]'
       OR COALESCE(request->>'world_id','') !~ '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'
       OR COALESCE(request->>'operation_id','') !~ '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$' THEN
        RAISE EXCEPTION 'invalid offline request identity or reason' USING ERRCODE='OA001';
    END IF;
    -- Verify the database owner's deployment binding. A session or role
    -- setting cannot authorize an offline invocation.
    IF NOT EXISTS (
           SELECT FROM public.game_admin_offline_executor_actors a
           JOIN pg_catalog.pg_roles r ON r.oid=a.executor_login
           WHERE r.rolname=session_user AND a.actor::text=request->>'operator'
             AND a.deployment=request->>'deployment'
       )
       OR COALESCE(request->>'deployment','') !~
           '^(test|staging):[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'
       OR NOT EXISTS (
           SELECT FROM pg_catalog.pg_db_role_setting s
           JOIN pg_catalog.pg_database d ON d.oid=s.setdatabase
           WHERE d.datname=current_database() AND s.setrole=0
             AND ('oteryn.offline_deployment=' || (request->>'deployment'))=ANY(s.setconfig)
       ) THEN
        RAISE EXCEPTION 'offline operation is disabled for this deployment' USING ERRCODE='42501';
    END IF;
    RETURN request;
END;
$$;

CREATE OR REPLACE FUNCTION public.game_admin_offline_status(p_request bytea)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    target_world uuid := (request->>'world_id')::uuid;
    operation_id uuid := (request->>'operation_id')::uuid;
    observation jsonb;
    observed timestamptz;
BEGIN
    IF request->'action' IS DISTINCT FROM '{"action":"status"}'::jsonb THEN
        RAISE EXCEPTION 'invalid offline status action' USING ERRCODE='OA001';
    END IF;
    PERFORM public.game_admin_offline_lock_world(target_world);
    observed := clock_timestamp();
    SELECT jsonb_build_object('operation_id',operation_id,'world_id',target_world,
        'state',COALESCE(a.state,'open'),'revision',a.revision,
        'observed_at',to_char(observed AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"'))
    INTO observation FROM (SELECT target_world AS world_id) w
    LEFT JOIN public.admin_world_admission a USING (world_id);

    INSERT INTO public.admin_command_ledger(
        ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
        canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
        started_at,finished_at,agent_id
    ) VALUES (
        operation_id,operation_id,operation_id,'offline.world.status',1,
        rtrim(translate(encode(sha256(p_request),'base64'),'+/','-_'),'='),
        p_request,'oteryn-game-ops',request->>'operator','R0',
        jsonb_build_object('world_id',target_world,'node_id',NULL,'character_id',NULL,'account_ref',NULL),
        'succeeded',jsonb_build_array(jsonb_build_object('world_admission_observed',observation)),
        transaction_timestamp(),observed,'oteryn-game-ops'
    );
    RETURN observation;
END;
$$;

CREATE OR REPLACE FUNCTION public.game_admin_offline_maintenance(p_canonical_request bytea)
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
    request := public.game_admin_offline_request(p_canonical_request);
    action := request->'action';
    IF jsonb_typeof(action) IS DISTINCT FROM 'object'
       OR action - ARRAY['action','enabled','expected_revision'] <> '{}'::jsonb
       OR action->>'action' IS DISTINCT FROM 'maintenance'
       OR jsonb_typeof(action->'enabled') IS DISTINCT FROM 'boolean'
       OR COALESCE(action->>'expected_revision','') = '' THEN
        RAISE EXCEPTION 'invalid offline maintenance request' USING ERRCODE = 'OA001';
    END IF;
    target_world := (request->>'world_id')::uuid;
    operation_id := (request->>'operation_id')::uuid;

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
        p_canonical_request, 'oteryn-game-ops', request->>'operator', 'R3',
        jsonb_build_object('world_id', target_world, 'node_id', NULL, 'character_id', NULL, 'account_ref', NULL),
        'succeeded', jsonb_build_array(result), transaction_timestamp(), completed, 'oteryn-game-ops'
    );
    INSERT INTO public.admin_node_receipts(operation_id, request_id, binding, receipt)
    VALUES (operation_id, operation_id, binding, receipt);
    RETURN receipt;
END;
$$;

CREATE OR REPLACE FUNCTION public.game_admin_offline_release_cleanup(p_session uuid)
RETURNS void
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
    terminal public.game_durability_reconnect_sessions%ROWTYPE;
    party uuid;
BEGIN
    IF NOT pg_has_role(session_user, 'oteryn_game_offline_executor', 'USAGE') THEN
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

CREATE OR REPLACE FUNCTION public.game_admin_offline_audit(
    p_request bytea,p_operation text,p_risk text,p_status text,
    p_character uuid,p_account uuid,p_effect jsonb
) RETURNS void LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    operation_id uuid := (request->>'operation_id')::uuid;
    binding text := rtrim(translate(encode(sha256(p_request),'base64'),'+/','-_'),'=');
BEGIN
    INSERT INTO public.admin_command_claims(operation_id,request_id,binding)
    VALUES(operation_id,operation_id,binding);
    INSERT INTO public.admin_command_ledger(
        ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
        canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
        started_at,finished_at,agent_id
    ) VALUES (
        operation_id,operation_id,operation_id,p_operation,1,binding,
        p_request,'oteryn-game-ops',request->>'operator',p_risk,
        jsonb_build_object('world_id',request->>'world_id','node_id',NULL,
            'character_id',p_character,'account_ref',p_account),
        p_status,jsonb_build_array(p_effect),transaction_timestamp(),clock_timestamp(),'oteryn-game-ops'
    );
END;
$$;

-- Clear grants left by earlier provisioning before rebuilding the allowlist.
REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA public FROM oteryn_game_offline_executor;
REVOKE ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public FROM oteryn_game_offline_executor;
REVOKE ALL PRIVILEGES ON ALL ROUTINES IN SCHEMA public FROM oteryn_game_offline_executor;
REVOKE ALL PRIVILEGES ON SCHEMA public FROM oteryn_game_offline_executor;

DO $$
DECLARE
    database_oid oid := (SELECT oid FROM pg_catalog.pg_database WHERE datname=current_database());
BEGIN
    EXECUTE format('REVOKE ALL PRIVILEGES ON DATABASE %I FROM oteryn_game_offline_executor',
        current_database());
    IF EXISTS (
        SELECT FROM pg_catalog.pg_shdepend
        WHERE (dbid=database_oid OR (classid='pg_catalog.pg_database'::regclass AND objid=database_oid))
          AND refclassid='pg_catalog.pg_authid'::regclass
          AND refobjid='oteryn_game_offline_executor'::regrole
    ) THEN
        RAISE EXCEPTION 'offline executor group has an unexpected database privilege or ownership'
            USING ERRCODE='42501';
    END IF;
END $$;
GRANT USAGE ON SCHEMA public TO oteryn_game_offline_executor;

-- Keep each grant and its revocation tied to the same object inventory.
DO $$
DECLARE
    permission record;
BEGIN
    FOR permission IN
        SELECT * FROM (VALUES
            ('_sqlx_migrations', NULL, 'TABLE', 'SELECT'),
            ('admin_command_claims', NULL, 'TABLE', 'SELECT'),
            ('admin_command_ledger', NULL, 'TABLE', 'SELECT'),
            ('admin_node_receipts', NULL, 'TABLE', 'SELECT'),
            ('game_admin_offline_request(bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_maintenance(bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_status(bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_activity_handoff_groups', NULL, 'TABLE', 'SELECT'),
            ('game_activity_handoff_participants', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_entries', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_placements', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_returns', NULL, 'TABLE', 'SELECT'),
            ('game_admin_offline_relocate(uuid,uuid,uuid,numeric,numeric,numeric,bytea,uuid,bigint,bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_character_pending_arrivals', NULL, 'TABLE', 'SELECT'),
            ('game_character_pending_respawns', NULL, 'TABLE', 'SELECT'),
            ('game_character_tutorial', NULL, 'TABLE', 'SELECT'),
            ('game_durability_admission_account_guards', NULL, 'TABLE', 'SELECT'),
            ('game_durability_admission_character_guards', NULL, 'TABLE', 'SELECT'),
            ('game_durability_admission_guard_history', NULL, 'TABLE', 'SELECT'),
            ('game_durability_fresh_admission_receipts', NULL, 'TABLE', 'SELECT'),
            ('game_durability_reconnect_attempts', NULL, 'TABLE', 'SELECT'),
            ('game_durability_reconnect_sessions', NULL, 'TABLE', 'SELECT'),
            ('game_durability_session_use_ledgers', NULL, 'TABLE', 'SELECT'),
            ('game_durability_session_use_memberships', NULL, 'TABLE', 'SELECT'),
            ('game_durability_transport_ref_reservations', NULL, 'TABLE', 'SELECT'),
            ('game_journal_export_settings', NULL, 'TABLE', 'SELECT'),
            ('game_platform_enforcement_configuration', NULL, 'TABLE', 'SELECT'),
            ('game_admin_offline_sanction(bytea,bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_prepare_logout(bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_prepare_relocation(bytea)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_offline_terminal(bytea,bigint,text)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_activity_session_origin_valid(uuid,uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_security_session_revoked(uuid)', NULL, 'FUNCTION', 'EXECUTE')
        ) AS grants(object_name, attribute_name, object_kind, privileges)
    LOOP
        EXECUTE format('REVOKE ALL ON %s public.%s FROM oteryn_game_offline_admin',
            permission.object_kind, permission.object_name);
        EXECUTE format('GRANT %s ON %s public.%s TO oteryn_game_offline_executor',
            permission.privileges, permission.object_kind, permission.object_name);
    END LOOP;
END $$;
GRANT EXECUTE ON FUNCTION public.game_admin_offline_lock_executor_slot()
    TO oteryn_game_offline_executor;
