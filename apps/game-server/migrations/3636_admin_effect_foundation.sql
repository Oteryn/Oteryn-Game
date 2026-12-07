-- Game control provisions the authority snapshot. Runtime and the outbound agent
-- can check it only while holding the same fence that serializes replacements.
CREATE TABLE admin_effect_authority (
    singleton boolean PRIMARY KEY CHECK (singleton),
    revision bigint NOT NULL CHECK (revision >= 0),
    environment text CHECK (environment IN ('test', 'pre-production', 'staging')),
    grants jsonb NOT NULL CHECK (jsonb_typeof(grants) = 'array'),
    CHECK ((revision = 0) = (environment IS NULL))
);
INSERT INTO admin_effect_authority VALUES (true, 0, NULL, '[]');

CREATE TABLE admin_effect_authorization_audit (
    request_id uuid PRIMARY KEY,
    operation_id uuid NOT NULL,
    authority_revision bigint NOT NULL CHECK (authority_revision > 0),
    requester text NOT NULL,
    approver text,
    approval_id text,
    approval_revision bigint,
    permission text NOT NULL,
    targets jsonb NOT NULL,
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    checked_xact xid8 NOT NULL DEFAULT pg_current_xact_id(),
    expires_at timestamptz NOT NULL
);

CREATE FUNCTION game_admin_replace_effect_authority(
    p_environment text, p_revision bigint, p_grants jsonb
) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF p_environment IS NULL OR p_revision IS NULL OR p_revision <= 0
        OR jsonb_typeof(p_grants) IS DISTINCT FROM 'array'
        OR jsonb_array_length(p_grants) > 4096 OR octet_length(p_grants::text) > 2097152 THEN
        RETURN false;
    END IF;
    UPDATE public.admin_effect_authority
    SET environment = p_environment, revision = p_revision, grants = p_grants
    WHERE singleton AND revision < p_revision
      AND (environment IS NULL OR environment = p_environment);
    RETURN FOUND;
END;
$$;

CREATE FUNCTION game_admin_authorize_effect(
    p_request jsonb, p_targets jsonb, p_required boolean
) RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    snapshot public.admin_effect_authority;
    requester text := p_request #>> '{actor,admin_id}';
    approver text;
    approval_revision bigint;
    permission text := p_request #>> '{actor,permission}';
    binding jsonb;
    target jsonb;
    expires timestamptz;
BEGIN
    SELECT * INTO STRICT snapshot FROM public.admin_effect_authority
    WHERE singleton FOR SHARE;
    IF snapshot.revision = 0 THEN
        RETURN CASE WHEN p_required IS FALSE THEN 'disabled' ELSE 'forbidden' END;
    END IF;
    IF p_request->>'kind' IS DISTINCT FROM 'command'
        OR requester IS NULL OR requester = '' OR permission IS NULL OR permission = ''
        OR jsonb_typeof(p_request->'target') IS DISTINCT FROM 'object'
        OR jsonb_typeof(p_targets) IS DISTINCT FROM 'array'
        OR jsonb_array_length(p_targets) NOT BETWEEN 1 AND 64 THEN
        RETURN 'forbidden';
    END IF;
    expires := (p_request->>'expires_at')::timestamptz;
    IF expires IS NULL OR p_request->>'issued_at' IS NULL OR clock_timestamp() >= expires
        OR clock_timestamp() < (p_request->>'issued_at')::timestamptz THEN
        RETURN 'expired';
    END IF;
    IF p_request->>'risk_class' = 'R4' AND p_request->>'dry_run' = 'false' THEN
        IF jsonb_array_length(p_request->'approvals') IS DISTINCT FROM 1 THEN
            RETURN 'forbidden';
        END IF;
        approver := p_request #>> '{approvals,0,admin_id}';
        IF approver IS NULL OR approver = '' OR approver = requester THEN
            RETURN 'forbidden';
        END IF;
        approval_revision := public.game_admin_current_effect_approval(p_request, snapshot.revision);
        IF approval_revision IS NULL THEN RETURN 'forbidden'; END IF;
    END IF;
    FOR target IN SELECT value FROM jsonb_array_elements(p_targets) LOOP
        IF jsonb_typeof(target) IS DISTINCT FROM 'object'
            OR NOT target @> jsonb_strip_nulls(p_request->'target') THEN
            RETURN 'forbidden';
        END IF;
        binding := jsonb_build_object(
            'operation', p_request->'operation', 'version', p_request->'operation_version',
            'permission', permission, 'target', target
        );
        IF NOT EXISTS (SELECT FROM jsonb_array_elements(snapshot.grants) g(value)
            WHERE g.value = binding || jsonb_build_object('admin_id', requester))
            OR (approver IS NOT NULL AND NOT EXISTS (
                SELECT FROM jsonb_array_elements(snapshot.grants) g(value)
                WHERE g.value = binding || jsonb_build_object('admin_id', approver))) THEN
            RETURN 'forbidden';
        END IF;
    END LOOP;
    INSERT INTO public.admin_effect_authorization_audit
        (request_id, operation_id, authority_revision, requester, approver,
         approval_id, approval_revision, permission, targets, expires_at)
    VALUES
        ((p_request->>'request_id')::uuid, (p_request->>'admin_operation_id')::uuid,
         snapshot.revision, requester, approver, p_request #>> '{approvals,0,approval_id}',
         approval_revision, permission, p_targets, expires);
    RETURN 'authorized';
END;
$$;

CREATE FUNCTION game_admin_effect_deadline() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF clock_timestamp() >= NEW.expires_at THEN
        RAISE EXCEPTION USING ERRCODE = 'AD001', MESSAGE = 'ADM effect deadline elapsed';
    END IF;
    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER admin_effect_authorization_deadline
AFTER INSERT ON admin_effect_authorization_audit DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW EXECUTE FUNCTION game_admin_effect_deadline();

REVOKE ALL ON admin_effect_authority, admin_effect_authorization_audit FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_replace_effect_authority(text, bigint, jsonb),
    game_admin_authorize_effect(jsonb, jsonb, boolean), game_admin_effect_deadline() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_replace_effect_authority(text, bigint, jsonb) TO oteryn_game_control;
GRANT SELECT ON admin_effect_authority, admin_effect_authorization_audit TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_authorize_effect(jsonb, jsonb, boolean)
    TO oteryn_game_admin_agent, oteryn_game_runtime;

-- The enforcement decision holds the account and admission locks while its
-- caller resolves this portfolio. An over-size portfolio fails authorization.
CREATE FUNCTION game_admin_sanction_effect_targets(p_account uuid, p_character uuid)
RETURNS jsonb LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    WITH subject AS (
        SELECT COALESCE(p_account, (SELECT account_id FROM public.game_character_roots
                                    WHERE character_id = p_character)) AS account_id
    ), worlds AS (
        SELECT world_id FROM public.game_character_roots c, subject s
        WHERE c.account_id = s.account_id AND c.lifecycle = 1
          AND (p_character IS NULL OR c.character_id = p_character)
        UNION
        SELECT world_id FROM public.game_durability_reconnect_sessions r, subject s
        WHERE r.account_id = s.account_id AND r.session_state IN (1, 2)
          AND (p_character IS NULL OR r.character_id = p_character)
        LIMIT 65
    )
    SELECT COALESCE(jsonb_agg(jsonb_build_object(
        'world_id', w.world_id, 'node_id', NULL,
        'character_id', p_character, 'account_ref', s.account_id
    ) ORDER BY w.world_id), '[]'::jsonb) FROM worlds w CROSS JOIN subject s
$$;
REVOKE ALL ON FUNCTION game_admin_sanction_effect_targets(uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_sanction_effect_targets(uuid, uuid) TO oteryn_game_admin_agent;

-- The deployment controller advances the epoch in Game. The owner row is
-- shared-locked for every effect, including the final receipt write.
CREATE TABLE admin_effect_owners (
    route text PRIMARY KEY,
    agent_id text NOT NULL CHECK (agent_id <> ''),
    owner_epoch bigint NOT NULL CHECK (owner_epoch BETWEEN 1 AND 9007199254740991)
);
CREATE TABLE admin_effect_commands (
    operation_id uuid PRIMARY KEY,
    issuer text NOT NULL,
    route text NOT NULL REFERENCES admin_effect_owners(route),
    intent_digest text NOT NULL
);
CREATE INDEX admin_effect_commands_route ON admin_effect_commands(route);
CREATE TABLE admin_effect_attempts (
    request_id uuid PRIMARY KEY,
    operation_id uuid NOT NULL REFERENCES admin_effect_commands(operation_id),
    agent_id text NOT NULL,
    owner_epoch bigint NOT NULL,
    envelope jsonb NOT NULL,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','committed','no_effect')),
    receipt jsonb,
    CHECK ((state = 'pending') = (receipt IS NULL))
);
CREATE INDEX admin_effect_attempts_command ON admin_effect_attempts(operation_id);
CREATE UNIQUE INDEX admin_effect_attempts_open ON admin_effect_attempts(operation_id)
    WHERE state IN ('pending', 'committed');

CREATE FUNCTION game_admin_set_effect_owner(p_route text, p_agent text, p_epoch bigint)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    INSERT INTO public.admin_effect_owners AS owner(route, agent_id, owner_epoch)
    VALUES (p_route, p_agent, p_epoch)
    ON CONFLICT (route) DO UPDATE SET agent_id = excluded.agent_id, owner_epoch = excluded.owner_epoch
    WHERE owner.owner_epoch < excluded.owner_epoch;
    RETURN FOUND;
END;
$$;

CREATE FUNCTION game_admin_register_effect_attempt(
    p_request jsonb, p_digest text, p_agent text, p_epoch bigint
) RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    environment text;
    route_key text := COALESCE('world/' || (p_request #>> '{target,world_id}'), 'global');
    logical_id uuid := (p_request->>'admin_operation_id')::uuid;
    delivery_id uuid := (p_request->>'request_id')::uuid;
    holder public.admin_effect_owners;
    command public.admin_effect_commands;
    attempt public.admin_effect_attempts;
BEGIN
    SELECT a.environment INTO environment FROM public.admin_effect_authority a WHERE singleton FOR SHARE;
    IF environment IS NULL THEN RETURN 'disabled'; END IF;
    IF p_request->>'kind' IS DISTINCT FROM 'command'
        OR p_digest IS NULL OR p_digest !~ '^[A-Za-z0-9_-]{43}$' THEN
        RETURN 'conflict';
    END IF;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch THEN
        RETURN 'superseded';
    END IF;
    INSERT INTO public.admin_effect_commands VALUES (logical_id, 'platform/' || environment, route_key, p_digest)
    ON CONFLICT DO NOTHING;
    SELECT * INTO STRICT command FROM public.admin_effect_commands WHERE operation_id = logical_id FOR UPDATE;
    IF command.issuer <> 'platform/' || environment OR command.route <> route_key THEN
        RETURN 'conflict';
    END IF;
    SELECT * INTO attempt FROM public.admin_effect_attempts WHERE request_id = delivery_id;
    IF FOUND THEN
        RETURN CASE
            WHEN attempt.envelope IS DISTINCT FROM p_request OR attempt.agent_id <> p_agent
                OR attempt.owner_epoch <> p_epoch THEN 'conflict'
            WHEN attempt.state = 'no_effect' AND attempt.receipt->>'reason' = 'ADM_IDEMPOTENCY_CONFLICT'
                THEN 'conflict_recorded'
            WHEN attempt.state <> 'no_effect' AND command.intent_digest = p_digest THEN 'registered'
            ELSE 'conflict'
        END;
    END IF;
    IF command.intent_digest = p_digest THEN
        INSERT INTO public.admin_effect_attempts(request_id, operation_id, agent_id, owner_epoch, envelope)
        VALUES (delivery_id, logical_id, p_agent, p_epoch, p_request)
        ON CONFLICT DO NOTHING;
        IF FOUND THEN RETURN 'registered'; END IF;
    END IF;
    -- Close a distinct conflicting delivery without changing the command or
    -- replacing the attempt that already owns its effect.
    INSERT INTO public.admin_effect_attempts(request_id,operation_id,agent_id,owner_epoch,envelope,state,receipt)
    VALUES (delivery_id,logical_id,p_agent,p_epoch,p_request,'no_effect',
        jsonb_build_object('ledger_id',gen_random_uuid(),'reason','ADM_IDEMPOTENCY_CONFLICT',
                           'closed_at',clock_timestamp()))
    ON CONFLICT DO NOTHING;
    RETURN CASE WHEN FOUND THEN 'conflict_recorded' ELSE 'conflict' END;
END;
$$;

CREATE FUNCTION game_admin_lock_effect_attempt(p_request jsonb, p_agent text)
RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    delivery_id uuid := (p_request->>'request_id')::uuid;
    route_key text := COALESCE('world/' || (p_request #>> '{target,world_id}'), 'global');
    holder public.admin_effect_owners;
    attempt public.admin_effect_attempts;
BEGIN
    IF (SELECT revision FROM public.admin_effect_authority WHERE singleton FOR SHARE) = 0 THEN
        RETURN 'disabled';
    END IF;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent THEN RETURN 'superseded'; END IF;
    SELECT * INTO attempt FROM public.admin_effect_attempts WHERE request_id = delivery_id FOR UPDATE;
    IF NOT FOUND OR attempt.envelope IS DISTINCT FROM p_request OR attempt.agent_id <> p_agent THEN
        RETURN 'conflict';
    END IF;
    IF attempt.owner_epoch <> holder.owner_epoch THEN RETURN 'superseded'; END IF;
    RETURN CASE attempt.state WHEN 'pending' THEN 'registered' WHEN 'committed' THEN 'recorded' ELSE 'conflict' END;
END;
$$;

CREATE FUNCTION game_admin_record_effect_attempt(
    p_request jsonb, p_agent text, p_receipt jsonb
) RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    decision text := public.game_admin_lock_effect_attempt(p_request, p_agent);
BEGIN
    IF decision <> 'registered' THEN RETURN decision; END IF;
    IF jsonb_typeof(p_receipt) IS DISTINCT FROM 'object'
        OR p_receipt->>'request_id' IS DISTINCT FROM p_request->>'request_id'
        OR COALESCE(p_receipt->>'admin_operation_id', p_receipt->>'operation_id')
            IS DISTINCT FROM p_request->>'admin_operation_id' THEN
        RETURN 'conflict';
    END IF;
    UPDATE public.admin_effect_attempts SET state = 'committed', receipt = p_receipt
    WHERE request_id = (p_request->>'request_id')::uuid;
    RETURN decision;
END;
$$;

REVOKE ALL ON admin_effect_owners, admin_effect_commands, admin_effect_attempts FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_set_effect_owner(text, text, bigint),
    game_admin_register_effect_attempt(jsonb, text, text, bigint),
    game_admin_lock_effect_attempt(jsonb, text), game_admin_record_effect_attempt(jsonb, text, jsonb)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_set_effect_owner(text, text, bigint) TO oteryn_game_control;
GRANT SELECT ON admin_effect_owners, admin_effect_commands, admin_effect_attempts TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_register_effect_attempt(jsonb, text, text, bigint) TO oteryn_game_admin_agent;
GRANT EXECUTE ON FUNCTION game_admin_lock_effect_attempt(jsonb, text),
    game_admin_record_effect_attempt(jsonb, text, jsonb)
    TO oteryn_game_admin_agent, oteryn_game_runtime;

CREATE FUNCTION game_admin_can_publish_attempt(p_request jsonb, p_agent text, p_epoch bigint)
RETURNS boolean LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT NOT EXISTS (SELECT FROM public.admin_effect_authority WHERE singleton AND revision > 0)
        OR EXISTS (
            SELECT FROM public.admin_effect_attempts a
            JOIN public.admin_effect_commands c USING (operation_id)
            JOIN public.admin_effect_owners o USING (route)
            WHERE a.request_id = (p_request->>'request_id')::uuid AND a.envelope = p_request
              AND a.agent_id = p_agent AND a.owner_epoch = p_epoch
              AND a.state IN ('committed', 'no_effect')
              AND o.agent_id = p_agent AND o.owner_epoch = p_epoch
        )
$$;
REVOKE ALL ON FUNCTION game_admin_can_publish_attempt(jsonb, text, bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_can_publish_attempt(jsonb, text, bigint) TO oteryn_game_admin_agent;

CREATE TABLE admin_effect_previews (
    preview_digest text PRIMARY KEY,
    intent_digest text NOT NULL,
    preview jsonb NOT NULL,
    request_id uuid NOT NULL REFERENCES admin_effect_attempts(request_id),
    valid_until timestamptz NOT NULL,
    produced_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX admin_effect_previews_request ON admin_effect_previews(request_id);

CREATE FUNCTION game_admin_store_effect_preview(
    p_request jsonb, p_digest text, p_preview jsonb
) RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF p_request->>'dry_run' IS DISTINCT FROM 'true'
        OR p_digest IS NULL OR p_digest !~ '^[A-Za-z0-9_-]{43}$'
        OR p_preview->>'contract' IS DISTINCT FROM 'oteryn.admin-effect-preview.v1'
        OR p_preview->>'intent_digest' IS NULL
        OR p_preview->>'operation' IS DISTINCT FROM p_request->>'operation'
        OR p_preview->'operation_version' IS DISTINCT FROM p_request->'operation_version'
        OR p_preview->'target' IS DISTINCT FROM p_request->'target'
        OR octet_length(p_preview::text) > 131072
        OR NOT EXISTS (SELECT FROM public.admin_effect_authorization_audit
                       WHERE request_id = (p_request->>'request_id')::uuid) THEN
        RETURN false;
    END IF;
    INSERT INTO public.admin_effect_previews AS old
        (preview_digest, intent_digest, preview, request_id, valid_until)
    VALUES (p_digest, p_preview->>'intent_digest', p_preview,
            (p_request->>'request_id')::uuid, clock_timestamp() + interval '30 minutes')
    ON CONFLICT (preview_digest) DO UPDATE
    SET request_id = excluded.request_id, valid_until = excluded.valid_until
    WHERE old.preview = excluded.preview;
    RETURN FOUND;
END;
$$;

CREATE FUNCTION game_admin_read_effect_preview(p_digest text, p_intent text)
RETURNS text LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT p.preview_digest FROM public.admin_effect_previews p
    JOIN public.admin_effect_attempts a ON a.request_id = p.request_id AND a.state = 'committed'
    WHERE p.preview_digest = p_digest AND p.intent_digest = p_intent
      AND p.valid_until > clock_timestamp()
$$;

REVOKE ALL ON admin_effect_previews FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_store_effect_preview(jsonb,text,jsonb),
    game_admin_read_effect_preview(text,text) FROM PUBLIC;
GRANT SELECT ON admin_effect_previews TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_store_effect_preview(jsonb,text,jsonb)
    TO oteryn_game_admin_agent, oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_admin_read_effect_preview(text,text) TO oteryn_game_admin_agent;

CREATE TABLE admin_effect_approvals (
    approval_id text PRIMARY KEY,
    evidence jsonb NOT NULL CHECK (jsonb_typeof(evidence) = 'object'),
    revision bigint NOT NULL CHECK (revision > 0),
    revoked boolean NOT NULL DEFAULT false
);

CREATE FUNCTION game_admin_record_effect_approval(p_evidence jsonb)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    authority_rev bigint;
    approved_at timestamptz := (p_evidence->>'approved_at')::timestamptz;
    step_up_at timestamptz := (p_evidence->>'approver_step_up_at')::timestamptz;
    approval_rev bigint := (p_evidence->>'approval_revision')::bigint;
    identity text := p_evidence->>'approval_id';
BEGIN
    SELECT revision INTO STRICT authority_rev FROM public.admin_effect_authority WHERE singleton FOR UPDATE;
    IF jsonb_typeof(p_evidence) IS DISTINCT FROM 'object'
        OR p_evidence->>'contract' IS DISTINCT FROM 'oteryn.admin-effect-approval.v1'
        OR p_evidence - ARRAY['contract','approval_id','operation_id','requester','approver',
            'approved_at','approver_step_up_at','authority_revision','approval_revision','preview_digest']
            <> '{}'::jsonb
        OR authority_rev = 0 OR authority_rev IS DISTINCT FROM (p_evidence->>'authority_revision')::bigint
        OR approval_rev IS NULL OR approval_rev <= 0 OR identity IS NULL OR identity = '' OR length(identity) > 128
        OR p_evidence->>'operation_id' IS NULL OR p_evidence->>'requester' IS NULL
        OR p_evidence->>'approver' IS NULL OR p_evidence->>'approver' = p_evidence->>'requester'
        OR approved_at IS NULL OR approved_at > clock_timestamp()
        OR clock_timestamp() >= approved_at + interval '30 minutes'
        OR step_up_at IS NULL OR step_up_at > approved_at
        OR step_up_at < approved_at - interval '5 minutes'
        OR NOT EXISTS (
            SELECT FROM public.admin_effect_previews p JOIN public.admin_effect_attempts a USING (request_id)
            WHERE p.preview_digest = p_evidence->>'preview_digest' AND a.state = 'committed'
              AND a.envelope #>> '{actor,admin_id}' = p_evidence->>'requester'
              AND a.operation_id <> (p_evidence->>'operation_id')::uuid
              AND p.produced_at <= approved_at AND p.valid_until > clock_timestamp()
        ) THEN
        RETURN false;
    END IF;
    INSERT INTO public.admin_effect_approvals(approval_id,evidence,revision)
    VALUES (identity,p_evidence,approval_rev) ON CONFLICT DO NOTHING;
    RETURN FOUND OR EXISTS (SELECT FROM public.admin_effect_approvals
        WHERE approval_id = identity AND evidence = p_evidence AND NOT revoked);
END;
$$;

CREATE FUNCTION game_admin_revoke_effect_approval(p_id text, p_revision bigint)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    PERFORM 1 FROM public.admin_effect_authority WHERE singleton FOR UPDATE;
    UPDATE public.admin_effect_approvals SET revision = p_revision, revoked = true
    WHERE approval_id = p_id AND NOT revoked AND revision < p_revision;
    RETURN FOUND;
END;
$$;

CREATE FUNCTION game_admin_current_effect_approval(p_request jsonb, p_authority_revision bigint)
RETURNS bigint LANGUAGE sql VOLATILE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT approval.revision
    FROM public.admin_effect_approvals approval
    JOIN public.admin_effect_previews preview
        ON preview.preview_digest = approval.evidence->>'preview_digest'
    JOIN public.admin_effect_attempts original ON original.request_id = preview.request_id
    WHERE approval.approval_id = p_request #>> '{approvals,0,approval_id}'
      AND NOT approval.revoked
      AND approval.evidence->>'operation_id' = p_request->>'admin_operation_id'
      AND approval.evidence->>'requester' = p_request #>> '{actor,admin_id}'
      AND approval.evidence->>'approver' = p_request #>> '{approvals,0,admin_id}'
      AND (approval.evidence->>'approved_at')::timestamptz = (p_request #>> '{approvals,0,approved_at}')::timestamptz
      AND (approval.evidence->>'approved_at')::timestamptz <= (p_request->>'issued_at')::timestamptz
      AND clock_timestamp() < (approval.evidence->>'approved_at')::timestamptz + interval '30 minutes'
      AND (approval.evidence->>'authority_revision')::bigint = p_authority_revision
      AND preview.preview_digest = p_request #>> '{params,preview_digest}'
      AND preview.valid_until > clock_timestamp() AND original.state = 'committed'
      AND (p_request #>> '{actor,step_up_at}')::timestamptz BETWEEN
            (p_request->>'issued_at')::timestamptz - interval '5 minutes' AND (p_request->>'issued_at')::timestamptz
      AND nullif(btrim(p_request #>> '{reason,ticket_ref}'), '') IS NOT NULL
      AND jsonb_build_array(
            original.envelope->'operation', original.envelope->'operation_version',
            original.envelope #> '{actor,admin_id}', original.envelope #> '{actor,permission}',
            original.envelope->'reason', original.envelope->'risk_class',
            original.envelope->'target', (original.envelope->'params') - 'preview_digest'::text
          ) = jsonb_build_array(
            p_request->'operation', p_request->'operation_version',
            p_request #> '{actor,admin_id}', p_request #> '{actor,permission}',
            p_request->'reason', p_request->'risk_class',
            p_request->'target', (p_request->'params') - 'preview_digest'::text
          )
$$;

REVOKE ALL ON admin_effect_approvals FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_record_effect_approval(jsonb),
    game_admin_revoke_effect_approval(text,bigint), game_admin_current_effect_approval(jsonb,bigint)
    FROM PUBLIC;
GRANT SELECT ON admin_effect_approvals TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_record_effect_approval(jsonb),
    game_admin_revoke_effect_approval(text,bigint) TO oteryn_game_control;

CREATE FUNCTION game_admin_reconcile_effect_ledger(
    p_issuer text, p_operation uuid, p_intent text, p_previous_request uuid,
    p_agent text, p_epoch bigint, p_close_reason text
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    route_key text;
    holder public.admin_effect_owners;
    command public.admin_effect_commands;
    attempt public.admin_effect_attempts;
BEGIN
    SELECT route INTO route_key FROM public.admin_effect_commands
    WHERE operation_id = p_operation AND issuer = p_issuer AND intent_digest = p_intent;
    IF NOT FOUND THEN RETURN NULL; END IF;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch THEN
        RETURN NULL;
    END IF;
    SELECT * INTO STRICT command FROM public.admin_effect_commands WHERE operation_id = p_operation FOR UPDATE;
    SELECT * INTO attempt FROM public.admin_effect_attempts
    WHERE request_id = p_previous_request AND operation_id = p_operation FOR UPDATE;
    IF NOT FOUND OR attempt.owner_epoch > holder.owner_epoch THEN RETURN NULL; END IF;

    IF attempt.state = 'pending' AND p_close_reason IS NOT NULL THEN
        IF attempt.owner_epoch < holder.owner_epoch THEN
            p_close_reason := 'ADM_AGENT_SUPERSEDED';
        ELSIF attempt.agent_id IS DISTINCT FROM p_agent OR p_close_reason NOT IN (
            'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
            'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
        ) THEN
            RETURN NULL;
        END IF;
        attempt.state := 'no_effect';
        attempt.receipt := jsonb_build_object(
            'ledger_id', gen_random_uuid(), 'reason', p_close_reason,
            'closed_at', clock_timestamp()
        );
        UPDATE public.admin_effect_attempts SET state = attempt.state, receipt = attempt.receipt
        WHERE request_id = attempt.request_id;
    END IF;

    RETURN jsonb_build_object(
        'contract', 'oteryn.admin-effect-ledger.v1',
        'issuer', command.issuer, 'admin_operation_id', p_operation, 'intent_digest', command.intent_digest,
        'request_id', p_previous_request, 'original_agent_id', attempt.agent_id,
        'original_owner_epoch', attempt.owner_epoch, 'current_agent_id', p_agent,
        'current_owner_epoch', p_epoch, 'status', CASE WHEN attempt.state = 'pending' THEN 'issued_unknown' ELSE attempt.state END,
        'receipt', attempt.receipt
    );
END;
$$;

CREATE FUNCTION game_admin_reconcile_local_effect(
    p_request jsonb, p_agent text, p_epoch bigint, p_close_reason text
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    command public.admin_effect_commands;
    prior public.admin_effect_attempts;
BEGIN
    IF NOT EXISTS (SELECT FROM public.admin_effect_authority WHERE singleton AND revision > 0) THEN
        RETURN '{"legacy":true}'::jsonb;
    END IF;
    SELECT * INTO prior FROM public.admin_effect_attempts WHERE request_id = (p_request->>'request_id')::uuid;
    IF NOT FOUND OR prior.envelope IS DISTINCT FROM p_request OR prior.owner_epoch IS DISTINCT FROM p_epoch
        OR prior.agent_id IS DISTINCT FROM p_agent THEN
        RETURN NULL;
    END IF;
    SELECT * INTO STRICT command FROM public.admin_effect_commands WHERE operation_id = prior.operation_id;
    RETURN public.game_admin_reconcile_effect_ledger(
        command.issuer, command.operation_id, command.intent_digest, prior.request_id,
        p_agent, p_epoch, p_close_reason
    );
END;
$$;

REVOKE ALL ON FUNCTION game_admin_reconcile_effect_ledger(text,uuid,text,uuid,text,bigint,text),
    game_admin_reconcile_local_effect(jsonb,text,bigint,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_effect_ledger(text,uuid,text,uuid,text,bigint,text)
    TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_local_effect(jsonb,text,bigint,text)
    TO oteryn_game_admin_agent;

CREATE TABLE admin_effect_jobs (
    job_id uuid PRIMARY KEY REFERENCES admin_effect_commands(operation_id),
    request_id uuid NOT NULL REFERENCES admin_effect_attempts(request_id),
    plan_digest text NOT NULL,
    plan jsonb NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX admin_effect_jobs_request ON admin_effect_jobs(request_id);
CREATE TABLE admin_effect_job_stages (
    stage_id uuid PRIMARY KEY,
    job_id uuid NOT NULL REFERENCES admin_effect_jobs(job_id),
    position integer NOT NULL CHECK (position BETWEEN 1 AND 32),
    stage jsonb NOT NULL,
    UNIQUE (job_id, position)
);
CREATE TABLE admin_effect_stage_decisions (
    stage_id uuid NOT NULL REFERENCES admin_effect_job_stages(stage_id),
    revision bigint NOT NULL CHECK (revision > 0),
    authority_revision bigint NOT NULL CHECK (authority_revision > 0),
    agent_id text NOT NULL,
    owner_epoch bigint NOT NULL,
    expires_at timestamptz NOT NULL,
    approval_id text,
    approved_revision bigint,
    authorized_xact xid8,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','committed','refused')),
    receipt jsonb,
    PRIMARY KEY (stage_id, revision),
    CHECK ((state = 'pending') = (receipt IS NULL))
);
CREATE UNIQUE INDEX admin_effect_stage_committed ON admin_effect_stage_decisions(stage_id)
    WHERE state = 'committed';

CREATE FUNCTION game_admin_admit_effect_job(
    p_request jsonb, p_agent text, p_plan jsonb, p_digest text
) RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    job uuid := (p_request->>'admin_operation_id')::uuid;
    delivery uuid := (p_request->>'request_id')::uuid;
    deadline timestamptz := (p_plan->>'expires_at')::timestamptz;
    checked_targets jsonb;
BEGIN
    IF public.game_admin_lock_effect_attempt(p_request,p_agent) <> 'registered'
        OR p_request->>'dry_run' IS DISTINCT FROM 'false'
        OR p_plan->>'contract' IS DISTINCT FROM 'oteryn.admin-effect-job.v1'
        OR p_plan->>'job_id' IS DISTINCT FROM p_request->>'admin_operation_id'
        OR p_digest IS NULL OR p_digest !~ '^[A-Za-z0-9_-]{43}$'
        OR p_digest IS DISTINCT FROM p_request #>> '{params,plan_digest}'
        OR deadline IS NULL OR deadline IS DISTINCT FROM (p_request #>> '{params,plan_expires_at}')::timestamptz
        OR deadline <= clock_timestamp()
        OR jsonb_typeof(p_plan->'stages') IS DISTINCT FROM 'array'
        OR jsonb_array_length(p_plan->'stages') NOT BETWEEN 1 AND 32
        OR octet_length(p_plan::text) > 131072 THEN
        RETURN false;
    END IF;
    SELECT targets INTO checked_targets FROM public.admin_effect_authorization_audit
    WHERE request_id = delivery AND checked_xact = pg_current_xact_id();
    IF NOT FOUND OR EXISTS (
        SELECT FROM jsonb_array_elements(p_plan->'stages') s(stage)
        WHERE nullif(s.stage->>'operation','') IS NULL
           OR (s.stage->>'expected_revision_digest') IS NULL
           OR (s.stage->>'expected_revision_digest') !~ '^[A-Za-z0-9_-]{43}$'
           OR s.stage->>'stage_id' IS NULL OR s.stage->>'stage_id' = job::text
           OR (s.stage->>'deadline')::timestamptz IS NULL
           OR (s.stage->>'deadline')::timestamptz <= clock_timestamp()
           OR (s.stage->>'deadline')::timestamptz > deadline
           OR jsonb_typeof(s.stage->'targets') IS DISTINCT FROM 'array'
           OR jsonb_array_length(s.stage->'targets') NOT BETWEEN 1 AND 64
           OR EXISTS (
                SELECT FROM jsonb_array_elements(s.stage->'targets') t(target)
                WHERE NOT EXISTS (SELECT FROM jsonb_array_elements(checked_targets) c(target)
                    WHERE c.target = t.target)
           )
    ) THEN
        RETURN false;
    END IF;
    INSERT INTO public.admin_effect_jobs VALUES (job,delivery,p_digest,p_plan,deadline)
    ON CONFLICT DO NOTHING;
    IF NOT FOUND THEN
        RETURN EXISTS (SELECT FROM public.admin_effect_jobs
            WHERE job_id = job AND request_id = delivery AND plan_digest = p_digest AND plan = p_plan);
    END IF;
    INSERT INTO public.admin_effect_job_stages
    SELECT (stage->>'stage_id')::uuid, job, position::integer, stage
    FROM jsonb_array_elements(p_plan->'stages') WITH ORDINALITY AS s(stage,position);
    RETURN true;
END;
$$;

CREATE FUNCTION game_admin_provision_stage_authority(
    p_stage uuid, p_revision bigint, p_plan_digest text, p_agent text, p_epoch bigint, p_expires timestamptz,
    p_approval_id text DEFAULT NULL
) RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    authority_revision bigint;
    holder public.admin_effect_owners;
    stage public.admin_effect_job_stages;
    job public.admin_effect_jobs;
    route_key text;
BEGIN
    SELECT revision INTO STRICT authority_revision FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    SELECT s.* INTO stage FROM public.admin_effect_job_stages s WHERE s.stage_id = p_stage;
    IF NOT FOUND OR authority_revision = 0 THEN RETURN false; END IF;
    SELECT j.* INTO STRICT job FROM public.admin_effect_jobs j WHERE j.job_id = stage.job_id;
    SELECT route INTO STRICT route_key FROM public.admin_effect_commands WHERE operation_id = job.job_id;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR job.plan_digest IS DISTINCT FROM p_plan_digest OR p_revision IS NULL OR p_revision <= 0
        OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch
        OR p_expires IS NULL OR p_expires <= clock_timestamp() OR p_expires > job.expires_at
        OR p_expires > (stage.stage->>'deadline')::timestamptz THEN
        RETURN false;
    END IF;
    PERFORM 1 FROM public.admin_effect_job_stages WHERE stage_id = p_stage FOR UPDATE;
    IF EXISTS (SELECT FROM public.admin_effect_stage_decisions
               WHERE stage_id = p_stage AND (revision >= p_revision OR state <> 'refused')) THEN
        RETURN false;
    END IF;
    INSERT INTO public.admin_effect_stage_decisions
        (stage_id,revision,authority_revision,agent_id,owner_epoch,expires_at,approval_id)
    VALUES (p_stage,p_revision,authority_revision,p_agent,p_epoch,p_expires,p_approval_id);
    RETURN true;
END;
$$;

CREATE FUNCTION game_admin_begin_effect_stage(
    p_stage uuid, p_revision bigint, p_agent text, p_epoch bigint, p_operation text, p_observed_digest text
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    snapshot public.admin_effect_authority;
    holder public.admin_effect_owners;
    stage public.admin_effect_job_stages;
    job public.admin_effect_jobs;
    decision public.admin_effect_stage_decisions;
    parent public.admin_effect_attempts;
    route_key text;
    required_grant jsonb;
    actor text;
    approver text;
    selected_approval public.admin_effect_approvals;
    target jsonb;
    refusal text;
BEGIN
    SELECT * INTO STRICT snapshot FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    SELECT s.* INTO stage FROM public.admin_effect_job_stages s WHERE s.stage_id = p_stage;
    IF NOT FOUND OR snapshot.revision = 0 THEN RETURN NULL; END IF;
    SELECT j.* INTO STRICT job FROM public.admin_effect_jobs j WHERE j.job_id = stage.job_id;
    SELECT route INTO STRICT route_key FROM public.admin_effect_commands WHERE operation_id = job.job_id;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch THEN
        RETURN NULL;
    END IF;
    PERFORM 1 FROM public.admin_effect_job_stages WHERE stage_id = p_stage FOR UPDATE;
    SELECT d.* INTO decision FROM public.admin_effect_stage_decisions d
    WHERE d.stage_id = p_stage AND d.revision = p_revision;
    IF NOT FOUND OR decision.agent_id IS DISTINCT FROM p_agent OR decision.owner_epoch IS DISTINCT FROM p_epoch
        OR stage.stage->>'operation' IS DISTINCT FROM p_operation THEN
        RETURN NULL;
    END IF;
    IF decision.state <> 'pending' THEN
        RETURN jsonb_build_object('status',decision.state,'receipt',decision.receipt);
    END IF;
    SELECT * INTO STRICT parent FROM public.admin_effect_attempts WHERE request_id = job.request_id;
    IF parent.state <> 'committed'
        OR COALESCE(parent.receipt->>'status','succeeded') NOT IN ('accepted','in_progress','succeeded')
        OR EXISTS (SELECT FROM public.admin_effect_job_stages prior
                   WHERE prior.job_id = job.job_id AND prior.position < stage.position
                     AND NOT EXISTS (SELECT FROM public.admin_effect_stage_decisions d
                                     WHERE d.stage_id = prior.stage_id AND d.state = 'committed')) THEN
        RETURN NULL;
    END IF;
    IF clock_timestamp() >= decision.expires_at OR clock_timestamp() >= job.expires_at THEN
        refusal := 'ADM_EXPIRED';
    ELSIF decision.authority_revision <> snapshot.revision THEN
        refusal := 'ADM_FORBIDDEN';
    ELSIF stage.stage->>'expected_revision_digest' IS DISTINCT FROM p_observed_digest THEN
        refusal := 'ADM_PREVIEW_STALE';
    ELSE
        actor := parent.envelope #>> '{actor,admin_id}';
        IF parent.envelope->>'risk_class' = 'R4' THEN
            SELECT approval.* INTO selected_approval
            FROM public.admin_effect_approvals approval JOIN public.admin_effect_previews preview
                ON preview.preview_digest = approval.evidence->>'preview_digest'
            WHERE approval.approval_id = COALESCE(decision.approval_id, parent.envelope #>> '{approvals,0,approval_id}')
              AND NOT approval.revoked AND preview.valid_until > clock_timestamp()
              AND approval.evidence->>'operation_id' = job.job_id::text
              AND approval.evidence->>'requester' = actor
              AND (approval.evidence->>'authority_revision')::bigint = snapshot.revision
              AND preview.preview_digest = parent.envelope #>> '{params,preview_digest}'
              AND clock_timestamp() < (approval.evidence->>'approved_at')::timestamptz + interval '30 minutes';
            approver := selected_approval.evidence->>'approver';
            IF approver IS NULL OR approver = actor THEN refusal := 'ADM_FORBIDDEN'; END IF;
        END IF;
        FOR target IN SELECT value FROM jsonb_array_elements(stage.stage->'targets') LOOP
            required_grant := jsonb_build_object('operation',parent.envelope->'operation',
                'version',parent.envelope->'operation_version','permission',parent.envelope #>> '{actor,permission}',
                'target',target);
            IF NOT EXISTS (SELECT FROM jsonb_array_elements(snapshot.grants) g(value)
                           WHERE g.value = required_grant || jsonb_build_object('admin_id',actor))
                OR (approver IS NOT NULL AND NOT EXISTS (
                    SELECT FROM jsonb_array_elements(snapshot.grants) g(value)
                    WHERE g.value = required_grant || jsonb_build_object('admin_id',approver))) THEN
                refusal := 'ADM_FORBIDDEN';
            END IF;
        END LOOP;
    END IF;
    IF refusal IS NOT NULL THEN
        decision.receipt := jsonb_build_object('stage_id',p_stage,'authorization_revision',p_revision,
            'code',refusal,'ledger_id',gen_random_uuid(),'completed_at',clock_timestamp());
        UPDATE public.admin_effect_stage_decisions SET state = 'refused', receipt = decision.receipt
        WHERE stage_id = p_stage AND revision = p_revision;
        RETURN jsonb_build_object('status','refused','receipt',decision.receipt);
    END IF;
    UPDATE public.admin_effect_stage_decisions SET authorized_xact = pg_current_xact_id(),
        approval_id = selected_approval.approval_id, approved_revision = selected_approval.revision
    WHERE stage_id = p_stage AND revision = p_revision;
    RETURN jsonb_build_object('status','authorized','stage',stage.stage);
END;
$$;

CREATE FUNCTION game_admin_commit_effect_stage(p_stage uuid, p_revision bigint, p_result jsonb)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    result jsonb;
BEGIN
    IF jsonb_typeof(p_result) IS DISTINCT FROM 'object' OR octet_length(p_result::text) > 65536 THEN
        RETURN NULL;
    END IF;
    UPDATE public.admin_effect_stage_decisions SET state = 'committed', receipt = jsonb_build_object(
        'stage_id',p_stage,'authorization_revision',p_revision,'ledger_id',gen_random_uuid(),
        'completed_at',clock_timestamp(),'result',p_result,'authority_revision',authority_revision,
        'approval_id',approval_id,'approval_revision',approved_revision)
    WHERE stage_id = p_stage AND revision = p_revision AND state = 'pending'
      AND authorized_xact = pg_current_xact_id() AND expires_at > clock_timestamp()
    RETURNING receipt INTO result;
    RETURN result;
END;
$$;

CREATE FUNCTION game_admin_effect_stage_commit_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE current_stage public.admin_effect_stage_decisions;
BEGIN
    SELECT * INTO STRICT current_stage FROM public.admin_effect_stage_decisions
    WHERE stage_id = NEW.stage_id AND revision = NEW.revision;
    IF current_stage.authorized_xact IS NOT NULL THEN
        IF current_stage.state <> 'committed' THEN
            RAISE EXCEPTION USING ERRCODE = 'AD002', MESSAGE = 'ADM stage authorized without a receipt';
        END IF;
        IF clock_timestamp() >= current_stage.expires_at THEN
            RAISE EXCEPTION USING ERRCODE = 'AD001', MESSAGE = 'ADM stage deadline elapsed';
        END IF;
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER admin_effect_stage_commit_guard AFTER UPDATE ON admin_effect_stage_decisions
DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_admin_effect_stage_commit_guard();

REVOKE ALL ON admin_effect_jobs, admin_effect_job_stages, admin_effect_stage_decisions FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_admit_effect_job(jsonb,text,jsonb,text),
    game_admin_provision_stage_authority(uuid,bigint,text,text,bigint,timestamptz,text),
    game_admin_begin_effect_stage(uuid,bigint,text,bigint,text,text),
    game_admin_commit_effect_stage(uuid,bigint,jsonb), game_admin_effect_stage_commit_guard() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_provision_stage_authority(uuid,bigint,text,text,bigint,timestamptz,text)
    TO oteryn_game_control;
GRANT SELECT ON admin_effect_jobs, admin_effect_job_stages, admin_effect_stage_decisions
    TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_admit_effect_job(jsonb,text,jsonb,text)
    TO oteryn_game_admin_agent, oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_admin_begin_effect_stage(uuid,bigint,text,bigint,text,text),
    game_admin_commit_effect_stage(uuid,bigint,jsonb) TO oteryn_game_runtime;

CREATE FUNCTION game_admin_read_effect_stage(
    p_stage uuid, p_revision bigint, p_plan_digest text, p_agent text, p_epoch bigint, p_close boolean
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    holder public.admin_effect_owners;
    stage public.admin_effect_job_stages;
    job public.admin_effect_jobs;
    decision public.admin_effect_stage_decisions;
    route_key text;
BEGIN
    SELECT s.* INTO stage FROM public.admin_effect_job_stages s WHERE s.stage_id = p_stage;
    IF NOT FOUND THEN RETURN NULL; END IF;
    SELECT j.* INTO STRICT job FROM public.admin_effect_jobs j WHERE j.job_id = stage.job_id;
    IF job.plan_digest IS DISTINCT FROM p_plan_digest THEN RETURN NULL; END IF;
    SELECT route INTO STRICT route_key FROM public.admin_effect_commands WHERE operation_id = job.job_id;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch THEN
        RETURN NULL;
    END IF;
    PERFORM 1 FROM public.admin_effect_job_stages WHERE stage_id = p_stage FOR UPDATE;
    SELECT d.* INTO decision FROM public.admin_effect_stage_decisions d
    WHERE d.stage_id = p_stage AND d.revision = p_revision FOR UPDATE;
    IF NOT FOUND OR decision.owner_epoch > p_epoch THEN RETURN NULL; END IF;
    IF decision.state = 'pending' AND p_close IS TRUE
        AND (decision.owner_epoch < p_epoch OR decision.expires_at <= clock_timestamp()) THEN
        decision.receipt := jsonb_build_object('stage_id',p_stage,'authorization_revision',p_revision,
            'code',CASE WHEN decision.owner_epoch < p_epoch THEN 'ADM_AGENT_SUPERSEDED' ELSE 'ADM_EXPIRED' END,
            'ledger_id',gen_random_uuid(),'completed_at',clock_timestamp());
        UPDATE public.admin_effect_stage_decisions SET state = 'refused', receipt = decision.receipt
        WHERE stage_id = p_stage AND revision = p_revision;
        decision.state := 'refused';
    END IF;
    RETURN jsonb_build_object('status',CASE decision.state WHEN 'pending' THEN 'issued_unknown' ELSE decision.state END,
        'receipt',decision.receipt,'original_agent_id',decision.agent_id,'original_owner_epoch',decision.owner_epoch,
        'current_agent_id',p_agent,'current_owner_epoch',p_epoch,'plan_digest',job.plan_digest);
END;
$$;
REVOKE ALL ON FUNCTION game_admin_read_effect_stage(uuid,bigint,text,text,bigint,boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_read_effect_stage(uuid,bigint,text,text,bigint,boolean)
    TO oteryn_game_control;
