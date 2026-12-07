-- GPO-3: Game-local permission and activation for an exact Channel.
CREATE TABLE game_admin_disconnect_grants (
    admin_id text NOT NULL,
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    PRIMARY KEY (admin_id, world_id, channel_id)
);
REVOKE ALL ON game_admin_disconnect_grants FROM PUBLIC;
GRANT SELECT, INSERT, DELETE ON game_admin_disconnect_grants TO oteryn_game_control;

-- Lock the current grant until the deciding transaction commits. The runtime
-- can verify a grant but cannot create one or keep using a revoked row.
CREATE FUNCTION game_admin_disconnect_authorized(text, uuid, uuid) RETURNS boolean
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT 1 FROM public.game_admin_disconnect_grants
         WHERE admin_id = $1 AND world_id = $2 AND channel_id = $3 FOR SHARE
    )
$$;
REVOKE ALL ON FUNCTION game_admin_disconnect_authorized(text, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_disconnect_authorized(text, uuid, uuid) TO oteryn_game_runtime;

CREATE TABLE game_admin_disconnect_previews (
    operation_id uuid PRIMARY KEY,
    request_id uuid UNIQUE NOT NULL,
    binding text NOT NULL,
    token text UNIQUE NOT NULL,
    snapshot_digest text NOT NULL,
    preview jsonb NOT NULL,
    consumed boolean NOT NULL DEFAULT false,
    expires_at timestamptz NOT NULL DEFAULT (clock_timestamp() + interval '5 minutes')
);
CREATE INDEX game_admin_disconnect_previews_expiry ON game_admin_disconnect_previews (expires_at);
REVOKE ALL ON game_admin_disconnect_previews FROM PUBLIC;
GRANT SELECT, INSERT, DELETE ON game_admin_disconnect_previews TO oteryn_game_runtime;
GRANT UPDATE (consumed) ON game_admin_disconnect_previews TO oteryn_game_runtime;
GRANT SELECT ON game_admin_disconnect_previews TO oteryn_game_control;

-- A pending receipt commits with the reconnect fence. It is also the fixed
-- provenance for the terminal receipt installed by the session owner.
CREATE TABLE game_admin_disconnect_pending (
    operation_id uuid PRIMARY KEY,
    request_id uuid UNIQUE NOT NULL,
    session_id uuid NOT NULL,
    session_generation numeric(20,0) NOT NULL,
    binding text NOT NULL,
    params_digest text NOT NULL,
    canonical_request bytea NOT NULL,
    agent_id text NOT NULL,
    ledger_id uuid NOT NULL DEFAULT uuidv7(),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (session_id, session_generation)
);
REVOKE ALL ON game_admin_disconnect_pending FROM PUBLIC;
GRANT SELECT, INSERT ON game_admin_disconnect_pending TO oteryn_game_runtime;
GRANT SELECT (binding) ON admin_command_claims TO oteryn_game_runtime;
GRANT SELECT ON game_admin_disconnect_pending TO oteryn_game_control;

CREATE FUNCTION game_admin_disconnect_reserve() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
BEGIN
    INSERT INTO public.admin_command_claims (operation_id, request_id, binding)
    VALUES (NEW.operation_id, NEW.request_id, NEW.binding);
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION game_admin_disconnect_reserve() FROM PUBLIC;
CREATE TRIGGER game_admin_disconnect_reserve
AFTER INSERT ON game_admin_disconnect_pending
FOR EACH ROW EXECUTE FUNCTION game_admin_disconnect_reserve();

-- Reconnect preparation and commit already reject a revoked generation. A
-- late proof publication by the same controller must also lose to the fence.
CREATE FUNCTION game_admin_disconnect_proof_fence() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM public.game_admin_disconnect_pending
         WHERE session_id = NEW.game_session_id AND session_generation = NEW.current_generation
    ) THEN
        RAISE EXCEPTION 'disconnect fenced proof publication' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION game_admin_disconnect_proof_fence() FROM PUBLIC;
CREATE TRIGGER game_admin_disconnect_proof_fence
BEFORE UPDATE OF reconnect_proof_hash ON game_durability_reconnect_sessions
FOR EACH ROW WHEN (NEW.security_revoked AND NEW.reconnect_proof_hash IS NOT NULL)
EXECUTE FUNCTION game_admin_disconnect_proof_fence();

-- Deferred so the native release has also retired attempts and released the
-- admission guards by the time terminal evidence is checked. Final receipt
-- and audit are written in that same native release transaction.
CREATE FUNCTION game_admin_disconnect_finish() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
DECLARE
    pending public.game_admin_disconnect_pending%ROWTYPE;
    request jsonb;
    finished timestamptz;
    finished_text text;
    result jsonb;
BEGIN
    SELECT * INTO pending FROM public.game_admin_disconnect_pending
     WHERE session_id = NEW.game_session_id AND session_generation = NEW.current_generation FOR UPDATE;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    request := convert_from(pending.canonical_request, 'UTF8')::jsonb;
    IF NOT EXISTS (
           SELECT 1 FROM public.game_durability_reconnect_sessions s
            WHERE s.game_session_id = pending.session_id AND s.current_generation = pending.session_generation
              AND s.session_state = 3 AND s.security_revoked AND s.reconnect_proof_hash IS NULL
              AND s.current_transport_ref IS NULL AND s.prepared_attempt_ref IS NULL
              AND s.world_id = (request->'target'->>'world_id')::uuid
              AND s.character_id = (request->'target'->>'character_id')::uuid
              AND s.account_id = (request->'target'->>'account_ref')::uuid
              AND s.runtime_scope_kind = 1 AND s.runtime_scope_world_id = s.world_id
              AND s.runtime_scope_channel_id = (request->'params'->>'channel_id')::uuid
       )
        OR EXISTS (SELECT 1 FROM public.game_durability_reconnect_attempts
                    WHERE game_session_id = NEW.game_session_id AND state IN (1, 5))
        OR EXISTS (SELECT 1 FROM public.game_durability_admission_character_guards
                    WHERE character_id = NEW.character_id AND holder_game_session_id = NEW.game_session_id)
        OR EXISTS (SELECT 1 FROM public.game_durability_admission_account_guards
                    WHERE account_id = NEW.account_id AND holder_game_session_id = NEW.game_session_id)
    THEN
        RETURN NULL;
    END IF;

    finished := clock_timestamp();
    finished_text := to_char(finished AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"');
    result := jsonb_build_object('operation', 'character.session.disconnect', 'result',
        jsonb_build_object(
            'end_state', 'ended', 'session', jsonb_build_object(
                'world_id', request->'target'->>'world_id', 'channel_id', request->'params'->>'channel_id',
                'character_id', request->'target'->>'character_id', 'active_session_id', pending.session_id,
                'session_generation', pending.session_generation::text
            ),
            'ended_at', finished_text, 'end_event_ref', pending.ledger_id
        )
    );
    INSERT INTO public.admin_command_ledger (
        ledger_id, request_id, admin_operation_id, operation, operation_version, params_digest,
        canonical_request, signer_key_id, admin_id, risk_class, target, status, effects,
        started_at, finished_at, agent_id
    ) VALUES (
        pending.ledger_id, pending.request_id, pending.operation_id, 'character.session.disconnect',
        1, pending.params_digest, pending.canonical_request, request->>'signer_key_id',
        request->'actor'->>'admin_id', 'R3', request->'target', 'succeeded',
        jsonb_build_array(result), pending.started_at, finished, pending.agent_id
    );
    -- The ADM-01 receipt trigger reclaims these exact identities in the same
    -- transaction. A competing writer cannot observe an unreserved identity.
    DELETE FROM public.admin_command_claims
     WHERE operation_id = pending.operation_id AND request_id = pending.request_id
       AND binding = pending.binding;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'disconnect lost its pending claim' USING ERRCODE = '23514';
    END IF;
    INSERT INTO public.admin_node_receipts (operation_id, request_id, binding, receipt)
    VALUES (pending.operation_id, pending.request_id, pending.binding,
        jsonb_build_object('operation_id', pending.operation_id, 'request_id', pending.request_id,
            'ledger_id', pending.ledger_id, 'completed_at', finished_text, 'preview', NULL, 'result', result));
    DELETE FROM public.game_admin_disconnect_pending WHERE operation_id = pending.operation_id;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION game_admin_disconnect_finish() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_admin_disconnect_finish
AFTER UPDATE ON game_durability_reconnect_sessions
DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW WHEN (OLD.session_state <> 3 AND NEW.session_state = 3 AND NEW.security_revoked)
EXECUTE FUNCTION game_admin_disconnect_finish();
