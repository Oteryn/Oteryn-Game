-- ADM-02 offline emergency authority. Provision membership only for the
-- dedicated login used by the root ops CLI.
-- Cap the transaction, including time spent between SQL calls or awaiting
-- COMMIT. Leave time for the two-second admission pass to take the locks.
-- Keep any shorter timeout already in force.
CREATE FUNCTION game_admin_offline_bound_transaction()
RETURNS void LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF (SELECT setting::integer FROM pg_settings WHERE name='transaction_timeout')
       NOT BETWEEN 1 AND 1000 THEN
        -- PostgreSQL does not reschedule an active timer when its value falls.
        PERFORM set_config('transaction_timeout','0',true);
        PERFORM set_config('transaction_timeout','1s',true);
    END IF;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_bound_transaction() FROM PUBLIC;

-- Lock the admission and assignment relations before proving that no node
-- holds the World. The caller keeps these locks until its transaction ends.
CREATE FUNCTION game_admin_offline_lock_world(p_world uuid)
RETURNS void
LANGUAGE plpgsql VOLATILE
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION 'offline World custody requires READ COMMITTED' USING ERRCODE = '25001';
    END IF;
    PERFORM public.game_admin_offline_bound_transaction();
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
    -- The deciding reads need fresh snapshots taken after the relation locks.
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

-- Shared identity check for offline effects and retained receipt lookup.
CREATE FUNCTION game_admin_offline_request(p_request bytea)
RETURNS jsonb LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb;
BEGIN
    IF NOT pg_has_role(session_user,'oteryn_game_offline_admin','USAGE')
       OR (NOT (SELECT rol.rolsuper FROM pg_roles rol WHERE rol.rolname=session_user)
           AND (pg_has_role(session_user,'oteryn_game_control','MEMBER')
                OR pg_has_role(session_user,'oteryn_game_runtime','MEMBER'))) THEN
        RAISE EXCEPTION 'offline operation requires a dedicated offline login' USING ERRCODE='42501';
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
    IF request->>'operator' IS DISTINCT FROM session_user::text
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
REVOKE ALL ON FUNCTION game_admin_offline_request(bytea) FROM PUBLIC;

CREATE FUNCTION game_admin_offline_status(p_request bytea)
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
        p_request,'oteryn-game-ops',session_user,'R0',
        jsonb_build_object('world_id',target_world,'node_id',NULL,'character_id',NULL,'account_ref',NULL),
        'succeeded',jsonb_build_array(jsonb_build_object('world_admission_observed',observation)),
        transaction_timestamp(),observed,'oteryn-game-ops'
    );
    RETURN observation;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_status(bytea) FROM PUBLIC;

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

-- Internal recovery fence for the checked relocation preparation and writer.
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
LANGUAGE plpgsql VOLATILE
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION 'offline recovery fence requires READ COMMITTED' USING ERRCODE = '25001';
    END IF;
    PERFORM public.game_admin_offline_bound_transaction();
    IF NOT pg_try_advisory_xact_lock_shared(hashtextextended('oteryn:character-recovery-admission', 0)) THEN
        RAISE EXCEPTION 'offline recovery fence is busy' USING ERRCODE = '55P03';
    END IF;
    -- Read the latest recovery event after synchronizing with its writer.
    RETURN QUERY
        SELECT r.authority_scope_id, r.recovery_generation::text, r.recovery_event_id::text,
               r.predecessor_generation::text, r.predecessor_digest, r.issued_at::text, r.issuer_identity
        FROM public.game_character_recovery_admissions r
        ORDER BY r.recovery_generation DESC LIMIT 1 FOR SHARE NOWAIT;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_offline_recovery_fence() FROM PUBLIC;

-- A position repair needs a row lock on its exact Character revision.
CREATE FUNCTION game_admin_offline_lock_character(
    p_world uuid, p_character uuid, p_revision numeric, p_lease_generation numeric
)
RETURNS TABLE (town_id integer)
LANGUAGE plpgsql
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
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

-- Return the seal and home-town evidence together for the exact relocation.
CREATE FUNCTION game_admin_offline_prepare_relocation(p_request bytea)
RETURNS TABLE (
    town_id integer, authority_scope_id text, recovery_generation text, recovery_event_id text,
    predecessor_generation text, predecessor_digest bytea, issued_at text, issuer_identity text
)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    action jsonb := request->'action';
    target jsonb := action->'request';
    recovery_event text := target->>'recovery_event';
    fence record;
BEGIN
    IF action->>'action' IS DISTINCT FROM 'relocate'
       OR action-ARRAY['action','request'] <> '{}'::jsonb
       OR jsonb_typeof(target) IS DISTINCT FROM 'object'
       OR target-ARRAY['channel','character','character_revision','lease_generation','write_sequence',
                       'bundle_digest','recovery_event','node_config'] <> '{}'::jsonb
       OR NOT COALESCE(public.game_character_is_uuid_v7((target->>'character')::uuid),false)
       OR NOT COALESCE(public.game_character_is_uuid_v7((target->>'channel')::uuid),false)
       OR NOT COALESCE((target->>'character_revision')::numeric BETWEEN 1 AND 18446744073709551615,false)
       OR NOT COALESCE((target->>'lease_generation')::numeric BETWEEN 1 AND 18446744073709551615,false)
       OR NOT COALESCE((target->>'write_sequence')::numeric BETWEEN 1 AND 18446744073709551615,false)
       OR COALESCE(target->>'bundle_digest','') !~ '^[0-9a-f]{64}$'
       OR COALESCE(recovery_event,'') !~ '^[0-9a-f]{32}$'
       OR COALESCE(octet_length(target->>'node_config'),0) NOT BETWEEN 1 AND 4096 THEN
        RAISE EXCEPTION 'invalid offline relocation' USING ERRCODE='OA001';
    END IF;
    SELECT f.* INTO fence FROM public.game_admin_offline_recovery_fence() f
    WHERE f.recovery_event_id=recovery_event::uuid::text;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'recovery event is stale' USING ERRCODE='OA005';
    END IF;
    RETURN QUERY
    SELECT c.town_id,fence.authority_scope_id,fence.recovery_generation,fence.recovery_event_id,
        fence.predecessor_generation,fence.predecessor_digest,fence.issued_at,fence.issuer_identity
    FROM public.game_admin_offline_lock_character(
        (request->>'world_id')::uuid,(target->>'character')::uuid,
        (target->>'character_revision')::numeric,(target->>'lease_generation')::numeric
    ) c;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_prepare_relocation(bytea) FROM PUBLIC;

-- The checked runtime bundle publishes its complete temple list for the map
-- that produced saved positions. Offline operators can only consume it.
CREATE TABLE game_content_activation_temples (
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    activation_sequence numeric(20,0) NOT NULL,
    map_digest bytea NOT NULL CHECK (octet_length(map_digest)=32),
    frame_digest bytea NOT NULL CHECK (octet_length(frame_digest)=32),
    bundle_digest bytea NOT NULL CHECK (octet_length(bundle_digest)=32),
    default_town bigint NOT NULL,
    temples jsonb NOT NULL,
    PRIMARY KEY (world_id,channel_id,activation_sequence,map_digest),
    FOREIGN KEY (world_id,channel_id,activation_sequence)
        REFERENCES game_content_activations(world_id,channel_id,activation_sequence)
);
REVOKE ALL ON game_content_activation_temples FROM PUBLIC;

CREATE FUNCTION game_content_record_activation_temples(
    p_world uuid,p_channel uuid,p_sequence numeric,p_artifact bytea,
    p_map bytea,p_frame bytea,p_bundle bytea,p_default bigint,p_temples jsonb,
    p_node uuid,p_registration numeric,p_secret bytea
) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
BEGIN
    IF NOT public.game_node_prove_current_incarnation(p_node,p_registration,p_secret) THEN
        RAISE EXCEPTION 'temple publisher is not current' USING ERRCODE='42501';
    END IF;
    PERFORM FROM public.game_runtime_scope_assignments a
    WHERE a.scope_key=decode('01','hex') || uuid_send(p_world) || uuid_send(p_channel)
      AND a.state=1 AND a.holder_node_id=p_node AND a.holder_registration_revision=p_registration
    FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'temple publisher does not hold the Channel' USING ERRCODE='42501';
    END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended(
        'oteryn:content-activation:' || p_world::text || ':' || p_channel::text,0));
    IF NOT EXISTS (
        SELECT FROM (SELECT a.activation_sequence,a.server_artifact_digest
        FROM public.game_content_activations a WHERE a.world_id=p_world AND a.channel_id=p_channel
        ORDER BY a.activation_sequence DESC LIMIT 1) current_activation
        WHERE activation_sequence=p_sequence AND server_artifact_digest=p_artifact
    ) THEN
        RAISE EXCEPTION 'temple source activation is stale' USING ERRCODE='OA005';
    END IF;
    IF jsonb_typeof(p_temples) IS DISTINCT FROM 'object'
       OR octet_length(p_temples::text)>65536
       OR p_default IS NULL OR p_default NOT BETWEEN 1 AND 4294967295 THEN
        RAISE EXCEPTION 'invalid temple catalogue' USING ERRCODE='OA001';
    END IF;
    IF EXISTS (
        SELECT FROM jsonb_each(p_temples) t
        WHERE t.key !~ '^[1-9][0-9]{0,9}$'
           OR t.value::text !~ '^\[[0-9]{1,5}, [0-9]{1,5}, -?[0-9]{1,3}\]$'
    ) THEN
        RAISE EXCEPTION 'invalid temple entry' USING ERRCODE='OA001';
    END IF;
    INSERT INTO public.game_content_activation_temples
    VALUES(p_world,p_channel,p_sequence,p_map,p_frame,p_bundle,p_default,p_temples)
    ON CONFLICT DO NOTHING;
    IF NOT EXISTS (SELECT FROM public.game_content_activation_temples t
        WHERE t.world_id=p_world AND t.channel_id=p_channel AND t.activation_sequence=p_sequence
          AND t.map_digest=p_map AND t.frame_digest=p_frame AND t.bundle_digest=p_bundle
          AND t.default_town=p_default AND t.temples=p_temples) THEN
        RAISE EXCEPTION 'temple catalogue conflicts with its retained map' USING ERRCODE='OA005';
    END IF;
END;
$$;
REVOKE ALL ON FUNCTION game_content_record_activation_temples(
    uuid,uuid,numeric,bytea,bytea,bytea,bytea,bigint,jsonb,uuid,numeric,bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_content_record_activation_temples(
    uuid,uuid,numeric,bytea,bytea,bytea,bytea,bigint,jsonb,uuid,numeric,bytea) TO oteryn_game_runtime;

CREATE FUNCTION game_admin_offline_relocate(
    p_world uuid,p_channel uuid,p_character uuid,p_revision numeric,p_lease numeric,
    p_write numeric,p_bundle bytea,p_recovery uuid,p_town bigint,p_request bytea
) RETURNS TABLE (x integer,y integer,floor smallint)
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    action jsonb := request->'action';
    target jsonb := action->'request';
    home_town integer;
    destination jsonb;
BEGIN
    IF (request->>'world_id')::uuid IS DISTINCT FROM p_world
       OR action->>'action' IS DISTINCT FROM 'relocate'
       OR action-ARRAY['action','request'] <> '{}'::jsonb
       OR jsonb_typeof(target) IS DISTINCT FROM 'object'
       OR target-ARRAY['channel','character','character_revision','lease_generation','write_sequence',
                        'bundle_digest','recovery_event','node_config'] <> '{}'::jsonb
       OR (target->>'channel')::uuid IS DISTINCT FROM p_channel
       OR (target->>'character')::uuid IS DISTINCT FROM p_character
       OR (target->>'character_revision')::numeric IS DISTINCT FROM p_revision
       OR (target->>'lease_generation')::numeric IS DISTINCT FROM p_lease
       OR (target->>'write_sequence')::numeric IS DISTINCT FROM p_write
       OR target->>'bundle_digest' IS DISTINCT FROM encode(p_bundle,'hex')
       OR target->>'recovery_event' IS DISTINCT FROM encode(uuid_send(p_recovery),'hex')
       OR COALESCE(octet_length(target->>'node_config'),0) NOT BETWEEN 1 AND 4096 THEN
        RAISE EXCEPTION 'position effect does not match the offline request' USING ERRCODE='OA001';
    END IF;
    PERFORM FROM public.game_admin_offline_recovery_fence() f
    WHERE f.recovery_event_id=p_recovery::text;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'recovery event is stale' USING ERRCODE='OA005';
    END IF;
    SELECT t.town_id INTO home_town FROM public.game_admin_offline_lock_character(
        p_world,p_character,p_revision,p_lease) t;
    IF NOT FOUND OR p_write IS NULL OR p_write NOT BETWEEN 1 AND 18446744073709551614 THEN
        RAISE EXCEPTION 'Character position key is stale' USING ERRCODE='OA005';
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended(
        'oteryn:content-activation:' || p_world::text || ':' || p_channel::text,0)) THEN
        RAISE EXCEPTION 'content activation is busy' USING ERRCODE='55P03';
    END IF;
    SELECT t.temples->p_town::text INTO destination
    FROM public.game_character_last_positions p
    JOIN LATERAL (
        SELECT a.activation_sequence,a.server_artifact_digest
        FROM public.game_content_activations a WHERE a.world_id=p_world AND a.channel_id=p_channel
        ORDER BY a.activation_sequence DESC LIMIT 1
    ) a ON a.server_artifact_digest=p.server_artifact_digest
    JOIN public.game_content_activation_temples t ON t.world_id=p_world AND t.channel_id=p_channel
         AND t.activation_sequence=a.activation_sequence AND t.map_digest=p.map_revision_digest
         AND t.frame_digest=p.coordinate_frame_digest AND t.bundle_digest=p_bundle
    WHERE p.character_id=p_character AND p.world_id=p_world AND p.character_lease_generation=p_lease
      AND p.write_sequence=p_write AND p_town=COALESCE(home_town::bigint,t.default_town)
    FOR UPDATE OF p;
    IF destination IS NULL THEN
        RAISE EXCEPTION 'temple is absent from the current saved-position activation' USING ERRCODE='OA007';
    END IF;
    RETURN QUERY UPDATE public.game_character_last_positions p SET
        tile_x=(destination->>0)::integer,tile_y=(destination->>1)::integer,
        tile_floor=(destination->>2)::smallint,write_sequence=p_write+1,
        house_key=NULL,origin_channel_id=NULL,
        origin_tile_x=NULL,origin_tile_y=NULL,origin_tile_floor=NULL
    WHERE p.character_id=p_character RETURNING p.tile_x,p.tile_y,p.tile_floor;
    PERFORM public.game_admin_offline_audit(p_request,'player.position.reset','R2','succeeded',
        p_character,NULL,jsonb_build_object('operation_id', request->>'operation_id',
            'world_id',p_world,'character_id',p_character,
            'effect',jsonb_build_object('effect','temple_relocated','x',destination->0,
                                        'y',destination->1,'floor',destination->2)));
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_relocate(uuid,uuid,uuid,numeric,numeric,numeric,bytea,uuid,bigint,bytea)
    FROM PUBLIC;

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

-- Internal audit writer. Only the checked operation functions can call it.
CREATE FUNCTION game_admin_offline_audit(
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
        p_request,'oteryn-game-ops',session_user,p_risk,
        jsonb_build_object('world_id',request->>'world_id','node_id',NULL,
            'character_id',p_character,'account_ref',p_account),
        p_status,jsonb_build_array(p_effect),transaction_timestamp(),clock_timestamp(),'oteryn-game-ops'
    );
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_audit(bytea,text,text,text,uuid,uuid,jsonb) FROM PUBLIC;

CREATE FUNCTION game_admin_offline_sanction(p_request bytea,p_mute_command bytea)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    decision jsonb := request->'action'->'decision';
    op_id uuid := (request->>'operation_id')::uuid;
    target_world uuid := (request->>'world_id')::uuid;
    target_character uuid := (decision->>'character')::uuid;
    requested_account uuid := (decision->>'account')::uuid;
    stream_id uuid := (decision->>'stream')::uuid;
    profile text := upper(decision->>'profile');
    revision bigint := (decision->>'revision')::bigint;
    prior bigint := (decision->>'prior')::bigint;
    starts bigint := (decision->>'start')::bigint;
    ends bigint := (decision->>'end')::bigint;
    policy bigint := (decision->>'mute_policy')::bigint;
    reason integer := (decision->>'mute_reason_code')::integer;
    observed_account uuid;
    existing public.game_platform_enforcement_streams%ROWTYPE;
    generation bigint;
    decided bigint;
    command_bytes bytea;
    command_digest text;
    result json;
    code text;
    result_state text := 'REJECTED';
    stream_state text := 'NONE';
    accepted_revision bigint := 0;
    effective_until bigint;
    runtime_effect text := 'NONE';
    fenced text[];
BEGIN
    IF request->'action'->>'action' IS DISTINCT FROM 'sanction'
       OR (request->'action')-ARRAY['action','decision'] <> '{}'::jsonb
       OR jsonb_typeof(decision) IS DISTINCT FROM 'object'
       OR decision-ARRAY['profile','character','account','stream','revision','prior','start','end',
                         'mute_policy','mute_reason_code'] <> '{}'::jsonb
       OR COALESCE(profile,'') NOT IN ('BAN_CHARACTER','MUTE')
       OR NOT COALESCE(public.game_character_is_uuid_v7(target_character),false)
       OR NOT COALESCE(public.game_character_is_uuid_v7(stream_id),false)
       OR (requested_account IS NOT NULL AND NOT public.game_character_is_uuid_v7(requested_account))
       OR revision IS NULL OR revision<=0
       OR (prior IS NOT NULL AND (prior<=0 OR prior>=revision OR starts IS NOT NULL OR ends IS NOT NULL))
       OR (prior IS NULL AND (starts IS NULL OR starts<=0 OR (ends IS NOT NULL AND ends<=starts)))
       OR (profile='BAN_CHARACTER' AND (policy IS NOT NULL OR reason IS NOT NULL))
       OR (profile='MUTE' AND (requested_account IS NULL OR policy IS NULL OR policy<=0
           OR reason IS NULL OR reason NOT BETWEEN 1 AND 65535
           OR (prior IS NULL AND (ends IS NULL OR ends::numeric-starts>86400000)))) THEN
        RAISE EXCEPTION 'invalid offline sanction' USING ERRCODE='OA001';
    END IF;
    PERFORM public.game_admin_offline_lock_world(target_world);
    generation := public.game_admin_enforcement_generation();
    IF generation IS NULL OR generation<=0 THEN
        RAISE EXCEPTION 'enforcement recovery is unavailable' USING ERRCODE='OA002';
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended('oteryn:platform-enforcement:operation:' || op_id::text,0))
       OR NOT pg_try_advisory_xact_lock(hashtextextended('oteryn:platform-enforcement:stream:' || stream_id::text,0)) THEN
        RAISE EXCEPTION 'enforcement owner is busy' USING ERRCODE='55P03';
    END IF;
    IF EXISTS (SELECT FROM public.game_platform_enforcement_receipts r WHERE r.operation_id=op_id) THEN
        RAISE EXCEPTION 'operation is already owned by enforcement' USING ERRCODE='23505';
    END IF;
    IF EXISTS (SELECT FROM public.game_durability_reconnect_sessions s
        WHERE s.character_id=target_character AND (requested_account IS NULL OR s.account_id=requested_account)
          AND s.session_state IN (1,2) AND (profile='MUTE' OR s.world_id<>target_world)) THEN
        RAISE EXCEPTION 'sanction target still has session custody' USING ERRCODE='OA004';
    END IF;
    SELECT t.target_account::uuid INTO observed_account
    FROM public.game_admin_enforcement_target(requested_account,target_character,ARRAY[target_world],prior IS NULL) t;
    decided := public.game_platform_enforcement_now_ms();
    SELECT s.* INTO existing FROM public.game_platform_enforcement_streams s
    WHERE s.sanction_stream_id=stream_id FOR UPDATE;

    IF observed_account IS NULL THEN
        code := 'TARGET_NOT_APPLICABLE';
    ELSE
        IF existing.sanction_stream_id IS NOT NULL THEN
            accepted_revision := existing.decision_revision;
            stream_state := CASE
                WHEN existing.state NOT IN ('PENDING','ACTIVE') THEN existing.state
                WHEN existing.expires_at_ms<=decided THEN 'EXPIRED'
                WHEN existing.effective_at_ms>decided THEN 'PENDING'
                ELSE 'ACTIVE' END;
            IF stream_state IN ('PENDING','ACTIVE') THEN
                effective_until := existing.expires_at_ms;
            END IF;
        END IF;
        code := CASE
            WHEN (profile='MUTE' AND NOT EXISTS (
                SELECT FROM public.game_platform_enforcement_configuration c
                WHERE c.singleton AND c.supported_policy_revision>=policy))
                OR existing.profile<>profile THEN 'CAPABILITY_CONFLICT'
            WHEN existing.sanction_stream_id IS NOT NULL AND
                (existing.account_id IS DISTINCT FROM observed_account OR
                 existing.character_id IS DISTINCT FROM target_character) THEN 'TARGET_MISMATCH'
            WHEN existing.decision_revision IS DISTINCT FROM prior THEN 'STALE_REVISION'
            WHEN prior IS NULL AND (starts>decided OR ends<=decided) THEN 'LIFECYCLE_CONFLICT'
            ELSE 'OK' END;
    END IF;
    IF code='OK' THEN
        accepted_revision := revision;
        IF prior IS NULL THEN
            INSERT INTO public.game_platform_enforcement_streams(
                sanction_stream_id,decision_revision,profile,account_id,character_id,state,
                effective_at_ms,expires_at_ms,reason_code,policy_revision,admin_origin)
            VALUES(stream_id,revision,profile,observed_account,target_character,'ACTIVE',starts,ends,reason,policy,true);
            IF profile='BAN_CHARACTER' THEN
                fenced := public.game_admin_enforcement_fence(stream_id,revision,observed_account,target_character);
            END IF;
            result_state := 'APPLIED';
            stream_state := 'ACTIVE';
            effective_until := ends;
            runtime_effect := CASE WHEN cardinality(fenced)>0 THEN 'ONLINE_APPLIED' ELSE 'ON_NEXT_ADMISSION' END;
        ELSE
            UPDATE public.game_platform_enforcement_streams s SET decision_revision=revision,state='REVOKED'
            WHERE s.sanction_stream_id=stream_id;
            result_state := 'REVOKED';
            stream_state := 'REVOKED';
            effective_until := NULL;
        END IF;
    END IF;

    -- Use the same field order as the shared Rust wire. All values written
    -- here are constrained identifiers, numbers or closed vocabulary.
    IF profile='MUTE' THEN
        command_bytes := convert_to(replace(json_build_object(
            'operation_id',op_id,'sanction_stream_id',stream_id,'command_version',1,
            'intent',CASE WHEN prior IS NULL THEN 'APPLY' ELSE 'REVOKE' END,'profile',profile,
            'decision_revision',revision,'prior_decision_revision',prior,'policy_revision',policy,
            'account_id',requested_account,'character_id',target_character,
            'effective_at_ms',starts,'expires_at_ms',ends,'reason_code',reason,
            'decided_at_ms',('x' || left(replace(op_id::text,'-',''),12))::bit(48)::bigint,
            'audit_ref',op_id,'correlation_id',op_id)::text,' ',''),'UTF8');
    ELSE
        command_bytes := convert_to(replace(json_build_object(
            'admin_binding',rtrim(translate(encode(sha256(p_request),'base64'),'+/','-_'),'='),
            'operation_id',op_id,'sanction_stream_id',stream_id)::text,' ',''),'UTF8');
    END IF;
    IF (profile='MUTE' AND p_mute_command IS DISTINCT FROM command_bytes)
       OR (profile='BAN_CHARACTER' AND p_mute_command IS NOT NULL) THEN
        RAISE EXCEPTION 'sanction command does not match its request' USING ERRCODE='OA001';
    END IF;
    command_digest := encode(sha256(command_bytes),'hex');
    result := json_build_object(
        'schema','oteryn.enforcement_result.v1','operation_id',op_id,'sanction_stream_id',stream_id,
        'command_digest',command_digest,'receipt_revision',1,'state',result_state,'result_code',code,
        'accepted_decision_revision',accepted_revision,'stream_state',stream_state,
        'effective_until_ms',effective_until,'runtime_effect',runtime_effect,
        'capability_revision','admin-control.v1','recovery_generation',generation,'decided_at_ms',decided);
    INSERT INTO public.game_platform_enforcement_receipts(
        operation_id,sanction_stream_id,command_bytes,command_digest,receipt_revision,result_bytes,publication_stopped)
    VALUES(op_id,stream_id,command_bytes,command_digest,1,
        convert_to(replace(result::text,' ',''),'UTF8'),true);
    PERFORM public.game_admin_offline_audit(p_request,
        CASE WHEN profile='MUTE' AND prior IS NULL THEN 'sanction.mute'
             WHEN profile='MUTE' THEN 'sanction.unmute'
             WHEN prior IS NULL THEN 'sanction.ban.character' ELSE 'sanction.revoke' END,
        CASE WHEN profile='MUTE' THEN 'R2' ELSE 'R3' END,
        CASE WHEN code='OK' THEN 'succeeded' ELSE 'failed' END,
        target_character,requested_account,result::jsonb);
    RETURN result::jsonb;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_sanction(bytea,bytea) FROM PUBLIC;

-- These helpers implement the existing admission envelope's network-order
-- numbers, length-prefixed text and unpadded URL-safe Base64.
CREATE FUNCTION game_admin_offline_wire_u64(value numeric)
RETURNS bytea LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog, pg_temp AS $$
    SELECT int8send(CASE WHEN value>9223372036854775807
                         THEN (value-18446744073709551616)::bigint ELSE value::bigint END)
$$;
CREATE FUNCTION game_admin_offline_wire_text(value text)
RETURNS bytea LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog, pg_temp AS $$
    SELECT int8send(octet_length(convert_to(value,'UTF8'))::bigint) || convert_to(value,'UTF8')
$$;
CREATE FUNCTION game_admin_offline_wire_payload(value text)
RETURNS bytea LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog, pg_temp AS $$
    SELECT decode(translate(p,'-_','+/') || repeat('=',(4-length(p)%4)%4),'base64')
    FROM (SELECT value::jsonb->>'payload' AS p) input
$$;
CREATE FUNCTION game_admin_offline_wire_envelope(value bytea)
RETURNS text LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog, pg_temp AS $$
    SELECT '{"version":1,"payload":"' ||
        rtrim(translate(replace(encode(value,'base64'),chr(10),''),'+/','-_'),'=') || '"}'
$$;
REVOKE ALL ON FUNCTION game_admin_offline_wire_u64(numeric),game_admin_offline_wire_text(text),
    game_admin_offline_wire_payload(text),game_admin_offline_wire_envelope(bytea) FROM PUBLIC;

-- Retain the immutable security/lease facts from the old binary state. Change
-- only the publication provenance and clear the exact terminal holder.
CREATE FUNCTION game_admin_offline_released_guard(
    old_wire bytea,guard_key bytea,purpose bytea,authority text,old_source numeric,
    old_decision text,old_publication numeric,decided bigint
) RETURNS bytea LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    before_precondition bytea := guard_key || public.game_admin_offline_wire_text(authority) || purpose
        || public.game_admin_offline_wire_u64(old_source) || public.game_admin_offline_wire_text(old_decision);
    offset_precondition integer := length(before_precondition)+16;
    offset_state integer;
    preserved_state bytea;
    new_publication bytea := public.game_admin_offline_wire_u64(old_publication+1);
BEGIN
    IF substring(old_wire FOR length(before_precondition)) IS DISTINCT FROM before_precondition THEN
        RAISE EXCEPTION 'guard witness does not match retained provenance' USING ERRCODE='OA002';
    END IF;
    offset_state := offset_precondition + CASE get_byte(old_wire,offset_precondition)
        WHEN 1 THEN CASE get_byte(old_wire,offset_precondition+1) WHEN 0 THEN 2 WHEN 1 THEN 10 END
        WHEN 2 THEN 9 END + 8;
    IF offset_state IS NULL THEN
        RAISE EXCEPTION 'guard witness has an invalid precondition' USING ERRCODE='OA002';
    END IF;
    IF purpose=decode('01','hex') THEN
        preserved_state := substring(old_wire FROM offset_state+1 FOR length(old_wire)-offset_state-41)
            || new_publication || decode('00','hex');
    ELSE
        preserved_state := substring(old_wire FROM offset_state+1 FOR length(old_wire)-offset_state-17)
            || decode('00','hex');
    END IF;
    RETURN guard_key || public.game_admin_offline_wire_text(authority) || purpose
        || public.game_admin_offline_wire_u64(old_source+1)
        || public.game_admin_offline_wire_text('grace-expiry-release:' || (old_source+1)::text)
        || int8send(decided) || int8send(0) || decode('02','hex')
        || public.game_admin_offline_wire_u64(old_publication) || new_publication || preserved_state;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_released_guard(bytea,bytea,bytea,text,numeric,text,numeric,bigint)
FROM PUBLIC;

CREATE FUNCTION game_admin_offline_logout_request(p_request bytea)
RETURNS jsonb LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    action jsonb := request->'action';
    target jsonb := action->'request';
    target_character uuid := (target->>'character')::uuid;
    target_session uuid := (target->>'session')::uuid;
    connection_generation numeric := (target->>'generation')::numeric;
BEGIN
    IF action->>'action' IS DISTINCT FROM 'logout'
       OR action-ARRAY['action','request'] <> '{}'::jsonb
       OR jsonb_typeof(target) IS DISTINCT FROM 'object'
       OR target-ARRAY['character','session','generation','require_kick'] <> '{}'::jsonb
       OR jsonb_typeof(target->'require_kick') IS DISTINCT FROM 'boolean'
       OR jsonb_typeof(target->'generation') IS DISTINCT FROM 'number'
       OR NOT COALESCE(public.game_character_is_uuid_v7(target_character),false)
       OR NOT COALESCE(public.game_character_is_uuid_v7(target_session),false)
       OR connection_generation IS NULL OR connection_generation<1 THEN
        RAISE EXCEPTION 'invalid offline release request' USING ERRCODE='OA001';
    END IF;
    RETURN request;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_logout_request(bytea) FROM PUBLIC;

-- Both release verbs must preserve the original Channel's item-recovery
-- route until the death writer has settled every selected drop or burn.
CREATE FUNCTION game_admin_offline_release_target(p_request jsonb)
RETURNS SETOF public.game_durability_reconnect_sessions
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    target jsonb := p_request->'action'->'request';
    target_world uuid := (p_request->>'world_id')::uuid;
BEGIN
    PERFORM public.game_admin_offline_lock_world(target_world);
    RETURN QUERY SELECT s.*
    FROM public.game_durability_reconnect_sessions s
    WHERE s.game_session_id=(target->>'session')::uuid AND s.character_id=(target->>'character')::uuid
      AND s.world_id=target_world AND s.runtime_scope_world_id=target_world
      AND s.current_generation=(target->>'generation')::numeric AND s.session_state IN (1,2)
      AND (NOT (target->>'require_kick')::boolean OR s.security_revoked)
      AND (s.activity_handoff_id IS NULL OR EXISTS (
          SELECT FROM public.game_activity_runtime_returns r
          WHERE r.handoff_id=s.activity_handoff_id AND r.character_id=s.character_id
            AND r.source_game_session_id=s.game_session_id))
      AND NOT EXISTS (
          SELECT FROM public.game_character_pending_respawns p
          WHERE p.character_id=s.character_id
            AND NOT public.game_player_death_items_complete(p.death_occurrence_id))
    FOR UPDATE OF s;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_release_target(jsonb) FROM PUBLIC;

CREATE FUNCTION game_admin_offline_prepare_logout(p_request bytea)
RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_logout_request(p_request);
BEGIN
    RETURN (SELECT s.account_id::text FROM public.game_admin_offline_release_target(request) s);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_prepare_logout(bytea) FROM PUBLIC;

CREATE FUNCTION game_admin_offline_terminal(p_request bytea,p_decided bigint,p_lifecycle text)
RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_logout_request(p_request);
    action jsonb := request->'action';
    target jsonb := action->'request';
    target_world uuid := (request->>'world_id')::uuid;
    target_character uuid := (target->>'character')::uuid;
    target_session uuid := (target->>'session')::uuid;
    connection_generation numeric := (target->>'generation')::numeric;
    require_kick boolean := (target->>'require_kick')::boolean;
    session_row public.game_durability_reconnect_sessions%ROWTYPE;
    origin public.game_durability_fresh_admission_receipts%ROWTYPE;
    account_guard public.game_durability_admission_account_guards%ROWTYPE;
    character_guard public.game_durability_admission_character_guards%ROWTYPE;
    account_key bytea;
    character_key bytea;
    old_account bytea;
    old_character bytea;
    new_account bytea;
    new_character bytea;
    lifecycle bytea;
    current_time_seconds bigint;
BEGIN
    SELECT s.* INTO session_row FROM public.game_admin_offline_release_target(request) s;
    IF NOT FOUND OR NOT COALESCE(public.game_activity_session_origin_valid(target_session,target_character),false) THEN
        RAISE EXCEPTION 'session custody changed or recovery is outstanding' USING ERRCODE='OA005';
    END IF;
    SELECT f.* INTO STRICT origin FROM public.game_durability_fresh_admission_receipts f
    WHERE f.replay_key=COALESCE(session_row.fresh_replay_key,session_row.initial_fresh_replay_key);
    SELECT a.* INTO account_guard FROM public.game_durability_admission_account_guards a
    WHERE a.account_id=session_row.account_id AND a.presence_character_id=target_character
      AND a.holder_game_session_id=target_session FOR UPDATE;
    SELECT c.* INTO character_guard FROM public.game_durability_admission_character_guards c
    WHERE c.character_id=target_character AND c.account_id=session_row.account_id AND c.world_id=target_world
      AND c.holder_game_session_id=target_session AND c.lease_generation=session_row.character_lease_generation FOR UPDATE;
    current_time_seconds := floor(extract(epoch FROM clock_timestamp()))::bigint;
    IF account_guard.account_id IS NULL OR character_guard.character_id IS NULL
       OR p_decided IS NULL OR p_decided<greatest(account_guard.source_observed_at,character_guard.source_observed_at,
          floor(extract(epoch FROM transaction_timestamp()))::bigint) OR p_decided>current_time_seconds
       OR account_guard.source_revision>=18446744073709551615
       OR character_guard.source_revision>=18446744073709551615
       OR account_guard.publication_revision>=18446744073709551615
       OR character_guard.publication_revision>=18446744073709551615 THEN
        RAISE EXCEPTION 'session guard or decision time is stale' USING ERRCODE='OA005';
    END IF;
    account_key := decode('01','hex') || public.game_admin_offline_wire_text(session_row.account_id::text);
    character_key := decode('02','hex') || uuid_send(target_character);
    old_account := public.game_admin_offline_wire_payload(account_guard.change_json);
    old_character := public.game_admin_offline_wire_payload(character_guard.change_json);
    new_account := public.game_admin_offline_released_guard(old_account,account_key,decode('01','hex'),
        account_guard.source_authority,account_guard.source_revision,account_guard.decision_identity,
        account_guard.publication_revision,p_decided);
    new_character := public.game_admin_offline_released_guard(old_character,character_key,decode('02','hex'),
        character_guard.source_authority,character_guard.source_revision,character_guard.decision_identity,
        character_guard.publication_revision,p_decided);

    lifecycle := account_key || uuid_send(origin.game_session_id) || uuid_send(origin.character_id)
        || uuid_send(origin.world_id) || uuid_send(origin.channel_id) || uuid_send(target_session)
        || public.game_admin_offline_wire_u64(origin.character_lease_generation)
        || public.game_admin_offline_wire_u64(origin.scope_ownership_generation)
        || public.game_admin_offline_wire_u64(origin.connection_generation) || origin.transport_ref
        || CASE WHEN session_row.session_state=2 THEN decode('01','hex') ELSE decode('02','hex') END
        || public.game_admin_offline_wire_u64(session_row.current_generation)
        || COALESCE(decode('01','hex') || session_row.current_transport_ref,decode('00','hex'))
        || uuid_send(target_character) || public.game_admin_offline_wire_u64(session_row.character_lease_generation)
        || CASE WHEN character_guard.eligible THEN decode('01','hex') || uuid_send(target_character)
                || uuid_send(target_world) ELSE decode('00','hex') END
        || set_byte(decode('00','hex'),0,session_row.runtime_scope_kind)
        || uuid_send(session_row.runtime_scope_world_id)
        || uuid_send(COALESCE(session_row.runtime_scope_channel_id,session_row.runtime_scope_instance_id))
        || public.game_admin_offline_wire_u64(session_row.scope_ownership_generation)
        || COALESCE(decode('01','hex') || public.game_admin_offline_wire_u64(session_row.control_loss_epoch),decode('00','hex'))
        || COALESCE(decode('01','hex') || int8send(session_row.original_grace_deadline),decode('00','hex'))
        || decode('02','hex') || old_account || old_character
        || decode('02','hex') || new_account || new_character || int8send(p_decided);
    IF p_lifecycle IS DISTINCT FROM public.game_admin_offline_wire_envelope(lifecycle) THEN
        RAISE EXCEPTION 'terminal receipt differs from durable custody' USING ERRCODE='OA005';
    END IF;

    UPDATE public.game_durability_reconnect_sessions s SET session_state=3,current_transport_ref=NULL,
        prepared_attempt_ref=NULL,boss_achievement_explicit_logout=false WHERE s.game_session_id=target_session;
    PERFORM public.game_admin_offline_release_cleanup(target_session);
    UPDATE public.game_durability_reconnect_attempts a SET state=4
    WHERE a.game_session_id=target_session AND a.state IN (1,5);
    UPDATE public.game_durability_admission_account_guards a SET presence_character_id=NULL,
        holder_game_session_id=NULL,publication_revision=a.publication_revision+1,source_revision=a.source_revision+1,
        decision_identity='grace-expiry-release:' || (a.source_revision+1)::text,source_observed_at=p_decided,
        clock_uncertainty_seconds=0,change_json=public.game_admin_offline_wire_envelope(new_account)
    WHERE a.account_id=session_row.account_id RETURNING a.* INTO account_guard;
    UPDATE public.game_durability_admission_character_guards c SET holder_game_session_id=NULL,
        publication_revision=c.publication_revision+1,source_revision=c.source_revision+1,
        decision_identity='grace-expiry-release:' || (c.source_revision+1)::text,source_observed_at=p_decided,
        clock_uncertainty_seconds=0,change_json=public.game_admin_offline_wire_envelope(new_character)
    WHERE c.character_id=target_character RETURNING c.* INTO character_guard;
    INSERT INTO public.game_durability_admission_guard_history(
        guard_key,publication_revision,source_authority,source_revision,decision_identity,change_json)
    VALUES (account_key,account_guard.publication_revision,account_guard.source_authority,
            account_guard.source_revision,account_guard.decision_identity,account_guard.change_json),
           (character_key,character_guard.publication_revision,character_guard.source_authority,
            character_guard.source_revision,character_guard.decision_identity,character_guard.change_json);
    INSERT INTO public.game_durability_admission_lifecycle_receipts(operation_key,operation_json,decided_at)
    VALUES (convert_to('claim-lifecycle-v1','UTF8') || uuid_send(target_session) || decode('01','hex'),
            p_lifecycle,p_decided);
    PERFORM public.game_admin_offline_audit(p_request,
        CASE WHEN require_kick THEN 'offline.character.kick_release' ELSE 'offline.character.force_logout' END,
        'R2','succeeded',target_character,NULL,jsonb_build_object(
            'operation_id',request->>'operation_id','world_id',target_world,'character_id',target_character,
            'effect',jsonb_build_object('effect','session_released','session_id',target_session,
                'generation',connection_generation,'decided_at',p_decided)));
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_terminal(bytea,bigint,text) FROM PUBLIC;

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
