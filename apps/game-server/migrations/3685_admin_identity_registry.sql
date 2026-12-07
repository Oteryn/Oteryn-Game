-- GPO-0 TBD-1. Reserve identities while the authority snapshot remains at revision zero.
CREATE TABLE admin_identity_registry (
    id uuid PRIMARY KEY,
    role text NOT NULL CHECK (role IN ('logical', 'delivery', 'disposition')),
    source text,
    route_key text,
    operation text,
    operation_version integer CHECK (operation_version > 0),
    intent_digest bytea CHECK (octet_length(intent_digest) = 32),
    envelope_fingerprint bytea CHECK (octet_length(envelope_fingerprint) = 32),
    claimant text,
    claimant_epoch bigint,
    admission_generation bigint,
    logical_id uuid REFERENCES admin_identity_registry(id),
    state text NOT NULL CHECK (state IN ('reserved', 'occupied_evidence_only', 'quarantined')),
    provenance jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (logical_id IS NULL OR (role = 'delivery' AND logical_id <> id)),
    CHECK (state <> 'reserved' OR
        (source IS NOT NULL AND operation IS NOT NULL AND operation_version IS NOT NULL
         AND intent_digest IS NOT NULL
         AND (role <> 'delivery' OR (logical_id IS NOT NULL AND envelope_fingerprint IS NOT NULL))))
);
CREATE INDEX admin_identity_registry_logical ON admin_identity_registry(logical_id);

CREATE TABLE admin_identity_import_report (
    id uuid PRIMARY KEY REFERENCES admin_identity_registry(id),
    state text NOT NULL CHECK (state IN ('occupied_evidence_only', 'quarantined')),
    evidence jsonb NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
REVOKE ALL ON admin_identity_registry, admin_identity_import_report FROM PUBLIC;
GRANT SELECT ON admin_identity_registry, admin_identity_import_report TO oteryn_game_control;

CREATE FUNCTION admin_identity_source() RETURNS text
LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT CASE
        WHEN rolsuper THEN NULL
        WHEN pg_has_role(session_user, 'oteryn_game_offline_admin', 'USAGE')
          AND NOT pg_has_role(session_user, 'oteryn_game_control', 'MEMBER')
          AND NOT pg_has_role(session_user, 'oteryn_game_runtime', 'MEMBER')
          AND NOT pg_has_role(session_user, 'oteryn_game_admin_agent', 'MEMBER')
        THEN 'offline/' || session_user
        WHEN pg_has_role(session_user, 'oteryn_game_admin_agent', 'USAGE')
          OR pg_has_role(session_user, 'oteryn_game_runtime', 'USAGE')
        THEN 'platform'
    END
    FROM pg_roles WHERE rolname = session_user
$$;

CREATE FUNCTION admin_identity_lock(p_logical_id uuid, p_delivery_id uuid) RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    identity_key integer;
BEGIN
    -- Sort the lock keys, since UUID order can differ from hash order.
    FOR identity_key IN
        SELECT DISTINCT hashtext(id::text) FROM unnest(ARRAY[p_logical_id, p_delivery_id]) AS key(id)
        WHERE id IS NOT NULL ORDER BY 1
    LOOP
        PERFORM pg_advisory_xact_lock(7347, identity_key);
    END LOOP;
END;
$$;

CREATE FUNCTION admin_identity_reserve(
    p_logical_id uuid, p_delivery_id uuid, p_operation text, p_operation_version int,
    p_intent_digest bytea, p_envelope_fingerprint bytea
) RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    principal text := public.admin_identity_source();
    logical public.admin_identity_registry;
    delivery public.admin_identity_registry;
BEGIN
    IF principal IS NULL THEN
        RAISE EXCEPTION 'identity reservation requires a writer principal' USING ERRCODE = '42501';
    END IF;
    IF p_logical_id IS NULL OR p_delivery_id IS NULL OR COALESCE(p_operation, '') = ''
       OR COALESCE(p_operation_version, 0) <= 0
       OR octet_length(p_intent_digest) IS DISTINCT FROM 32
       OR octet_length(p_envelope_fingerprint) IS DISTINCT FROM 32 THEN
        RETURN 'conflict';
    END IF;
    PERFORM FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    PERFORM public.admin_identity_lock(p_logical_id, p_delivery_id);
    SELECT * INTO logical FROM public.admin_identity_registry WHERE id = p_logical_id;
    SELECT * INTO delivery FROM public.admin_identity_registry WHERE id = p_delivery_id;

    IF logical.id IS NOT NULL AND
        (logical.state <> 'reserved' OR logical.role <> 'logical'
         OR (logical.source, logical.operation, logical.operation_version, logical.intent_digest)
            IS DISTINCT FROM (principal, p_operation, p_operation_version, p_intent_digest)) THEN
        RETURN 'conflict';
    END IF;
    IF delivery.id IS NOT NULL THEN
        IF logical.id IS NOT NULL AND delivery.state = 'reserved'
           AND ((p_logical_id = p_delivery_id AND delivery.role = 'logical')
                OR (delivery.role = 'delivery' AND delivery.logical_id = p_logical_id))
           AND (delivery.source, delivery.operation, delivery.operation_version, delivery.intent_digest,
                delivery.envelope_fingerprint)
               IS NOT DISTINCT FROM
               (principal, p_operation, p_operation_version, p_intent_digest, p_envelope_fingerprint) THEN
            RETURN 'matched';
        END IF;
        RETURN 'conflict';
    END IF;

    IF logical.id IS NULL THEN
        INSERT INTO public.admin_identity_registry
            (id, role, source, operation, operation_version, intent_digest, envelope_fingerprint, state, provenance)
        VALUES (p_logical_id, 'logical', principal, p_operation, p_operation_version, p_intent_digest,
            CASE WHEN p_logical_id = p_delivery_id THEN p_envelope_fingerprint END,
            'reserved', jsonb_build_object('principal', session_user));
    END IF;
    IF p_logical_id <> p_delivery_id THEN
        INSERT INTO public.admin_identity_registry
            (id, role, source, operation, operation_version, intent_digest, envelope_fingerprint,
             logical_id, state, provenance)
        VALUES (p_delivery_id, 'delivery', principal, p_operation, p_operation_version, p_intent_digest,
            p_envelope_fingerprint, p_logical_id, 'reserved', jsonb_build_object('principal', session_user));
    END IF;
    RETURN 'reserved';
END;
$$;

CREATE FUNCTION admin_identity_check(
    p_logical_id uuid, p_delivery_id uuid, p_operation text, p_intent_digest bytea
) RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT EXISTS (
        SELECT FROM public.admin_identity_registry l
        JOIN public.admin_identity_registry d ON d.id = p_delivery_id
        WHERE l.id = p_logical_id AND l.role = 'logical'
          AND (d.id = l.id OR (d.role = 'delivery' AND d.logical_id = l.id))
          AND l.state = 'reserved' AND d.state = 'reserved' AND d.envelope_fingerprint IS NOT NULL
          AND d.source = l.source
          AND (l.source = public.admin_identity_source() OR (
              l.source = 'platform'
              AND pg_has_role(session_user, 'oteryn_game_control', 'USAGE')
              AND NOT pg_has_role(session_user, 'oteryn_game_offline_admin', 'MEMBER')))
          AND d.operation_version = l.operation_version
          AND d.operation = l.operation AND l.operation = p_operation
          AND d.intent_digest = l.intent_digest AND l.intent_digest = p_intent_digest
    )
$$;

REVOKE ALL ON FUNCTION admin_identity_source(), admin_identity_lock(uuid,uuid),
    admin_identity_reserve(uuid,uuid,text,int,bytea,bytea), admin_identity_check(uuid,uuid,text,bytea)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_identity_reserve(uuid,uuid,text,int,bytea,bytea)
    TO oteryn_game_admin_agent, oteryn_game_runtime, oteryn_game_offline_admin;

-- Match the contract's canonical JSON digests. PostgreSQL's shortest binary64
-- representation uses the same decimal digits, with different exponent cutoffs.
CREATE FUNCTION admin_identity_canonical(p_value jsonb) RETURNS text
LANGUAGE plpgsql IMMUTABLE STRICT SET search_path = pg_catalog SET extra_float_digits = 3 AS $$
DECLARE
    canonical text;
    number double precision;
BEGIN
    CASE jsonb_typeof(p_value)
    WHEN 'object' THEN
        SELECT '{' || COALESCE(string_agg(to_json(key)::text || ':' || public.admin_identity_canonical(value),
                   ',' ORDER BY (SELECT COALESCE(array_agg(CASE
                       WHEN ascii(c) >= 65536 THEN ascii(c) - 65536 + 55296
                       WHEN ascii(c) >= 57344 THEN ascii(c) - 2048 + 1048576
                       ELSE ascii(c) END ORDER BY ord), ARRAY[]::integer[])
                       FROM regexp_split_to_table(key, '') WITH ORDINALITY AS chars(c, ord))), '') || '}'
        INTO canonical FROM jsonb_each(p_value);
    WHEN 'array' THEN
        SELECT '[' || COALESCE(string_agg(public.admin_identity_canonical(value), ',' ORDER BY ord), '') || ']'
        INTO canonical FROM jsonb_array_elements(p_value) WITH ORDINALITY AS elements(value, ord);
    WHEN 'number' THEN
        number := p_value::double precision;
        canonical := CASE
            WHEN number = 0 THEN '0'
            WHEN abs(number) >= 1e-6 AND abs(number) < 1e21 THEN trim_scale(number::text::numeric)::text
            ELSE regexp_replace(number::text, 'e([+-])0+', 'e\1')
        END;
    ELSE
        canonical := p_value::text;
    END CASE;
    RETURN canonical;
END;
$$;

CREATE FUNCTION admin_identity_digest(p_value jsonb) RETURNS bytea
LANGUAGE plpgsql IMMUTABLE STRICT SET search_path = pg_catalog AS $$
BEGIN
    RETURN sha256(convert_to(public.admin_identity_canonical(p_value), 'UTF8'));
EXCEPTION WHEN numeric_value_out_of_range THEN
    RETURN NULL;
END;
$$;

CREATE FUNCTION admin_identity_digest_text(p_digest bytea) RETURNS text
LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog AS $$
    SELECT rtrim(translate(encode(p_digest, 'base64'), '+/', '-_'), '=')
$$;

CREATE FUNCTION admin_identity_intent(p_request jsonb) RETURNS bytea
LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog AS $$
    SELECT public.admin_identity_digest(jsonb_build_array(
        'oteryn.adm-effect-command.v1',
        public.admin_identity_digest_text(public.admin_identity_digest(jsonb_build_array(
            'oteryn.adm-effect-intent.v1', p_request->'operation', p_request->'operation_version',
            p_request#>'{actor,admin_id}', p_request#>'{actor,permission}', p_request->'reason',
            p_request->'risk_class', p_request->'target',
            CASE WHEN jsonb_typeof(p_request->'params') = 'object' THEN (p_request->'params') - 'preview_digest' END
        ))), p_request->'dry_run', p_request#>'{params,preview_digest}'
    ))
$$;

CREATE FUNCTION admin_identity_platform_request(p_request jsonb, p_logical uuid, p_delivery uuid)
RETURNS boolean LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT COALESCE(
        p_request->>'contract' = 'oteryn.admin-control.v1'
        AND p_request->>'request_id' = p_delivery::text
        AND p_request->>'admin_operation_id' = p_logical::text
        AND p_request->>'kind' IN ('command', 'query')
        AND COALESCE(p_request->>'operation', '') <> ''
        AND p_request->>'operation_version' ~ '^[1-9][0-9]*$'
        AND pg_input_is_valid(p_request->>'operation_version', 'integer')
        AND jsonb_typeof(p_request->'params') = 'object'
        AND jsonb_typeof(p_request->'target') = 'object'
        AND jsonb_typeof(p_request->'dry_run') = 'boolean'
        AND COALESCE(p_request#>>'{actor,admin_id}', '') <> ''
        AND COALESCE(p_request#>>'{actor,permission}', '') <> ''
        AND COALESCE(p_request->>'signer_key_id', '') <> ''
        AND p_request->>'signature' ~ '^[A-Za-z0-9_-]{86}$', false)
$$;

-- The agent verifies ADM ingress before journalling it. The runtime consumes
-- that exact envelope. A reservation alone carries no request or writer proof.
CREATE FUNCTION admin_identity_bind_platform(
    p_request jsonb, p_agent text, p_epoch bigint, p_binding text
) RETURNS boolean LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    logical uuid;
    delivery uuid;
    bound_route text := COALESCE('world/' || (p_request#>>'{target,world_id}'), 'global');
    intent bytea;
    authority_revision bigint;
    owner public.admin_effect_owners;
BEGIN
    IF public.admin_identity_source() IS DISTINCT FROM 'platform'
       OR NOT pg_has_role(session_user, 'oteryn_game_admin_agent', 'USAGE')
       OR NOT COALESCE(pg_input_is_valid(p_request->>'admin_operation_id', 'uuid'), false)
       OR NOT COALESCE(pg_input_is_valid(p_request->>'request_id', 'uuid'), false)
       OR COALESCE(p_agent, '') = '' OR COALESCE(p_epoch, 0) <= 0 THEN
        RETURN false;
    END IF;
    logical := (p_request->>'admin_operation_id')::uuid;
    delivery := (p_request->>'request_id')::uuid;
    IF NOT public.admin_identity_platform_request(p_request, logical, delivery) THEN
        RETURN false;
    END IF;

    SELECT revision INTO STRICT authority_revision FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    IF authority_revision > 0 THEN
        SELECT * INTO owner FROM public.admin_effect_owners o WHERE o.route = bound_route FOR SHARE;
        IF (owner.agent_id, owner.owner_epoch) IS DISTINCT FROM (p_agent, p_epoch) THEN
            RETURN false;
        END IF;
    END IF;
    intent := public.admin_identity_intent(p_request);
    -- Discover and validate the route and original claimant before a write,
    -- including when another delivery already owns the logical ID.
    PERFORM public.admin_identity_lock(logical, delivery);
    IF EXISTS (
        SELECT FROM public.admin_identity_registry i
        WHERE (i.id = logical AND i.route_key IS NOT NULL AND i.route_key <> bound_route)
           OR (i.id = delivery AND i.claimant IS NOT NULL
               AND (i.claimant, i.claimant_epoch) IS DISTINCT FROM (p_agent, p_epoch))
           OR (i.id = delivery AND i.provenance ? 'binding' AND p_binding IS NOT NULL
               AND i.provenance->>'binding' IS DISTINCT FROM p_binding)
    ) OR public.admin_identity_reserve(logical, delivery, p_request->>'operation',
            (p_request->>'operation_version')::integer, intent, public.admin_identity_digest(p_request)) = 'conflict' THEN
        RETURN false;
    END IF;

    UPDATE public.admin_identity_registry SET route_key = bound_route
    WHERE id IN (logical, delivery) AND route_key IS NULL;
    UPDATE public.admin_identity_registry
    SET claimant = p_agent, claimant_epoch = p_epoch,
        provenance = provenance || jsonb_build_object('request', p_request)
                     || CASE WHEN p_binding IS NULL THEN '{}'::jsonb ELSE jsonb_build_object('binding', p_binding) END
    WHERE id = delivery;
    RETURN true;
END;
$$;

REVOKE ALL ON FUNCTION admin_identity_canonical(jsonb), admin_identity_digest(jsonb),
    admin_identity_digest_text(bytea), admin_identity_intent(jsonb), admin_identity_platform_request(jsonb,uuid,uuid),
    admin_identity_bind_platform(jsonb,text,bigint,text) FROM PUBLIC;

CREATE FUNCTION admin_identity_offline_operation(p_request jsonb) RETURNS text
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT CASE p_request#>>'{action,action}'
        WHEN 'maintenance' THEN 'world.state.set'
        WHEN 'relocate' THEN 'player.position.reset'
        WHEN 'logout' THEN CASE p_request#>>'{action,request,require_kick}'
            WHEN 'true' THEN 'offline.character.kick_release'
            WHEN 'false' THEN 'offline.character.force_logout' END
        WHEN 'sanction' THEN CASE upper(p_request#>>'{action,decision,profile}')
            WHEN 'MUTE' THEN CASE WHEN p_request#>>'{action,decision,prior}' IS NULL
                THEN 'sanction.mute' ELSE 'sanction.unmute' END
            WHEN 'BAN_CHARACTER' THEN CASE WHEN p_request#>>'{action,decision,prior}' IS NULL
                THEN 'sanction.ban.character' ELSE 'sanction.revoke' END END
    END
$$;
REVOKE ALL ON FUNCTION admin_identity_offline_operation(jsonb) FROM PUBLIC;

CREATE FUNCTION admin_identity_bind_offline(p_request bytea, p_request_json jsonb) RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    identity uuid := (p_request_json->>'operation_id')::uuid;
    operation_name text := public.admin_identity_offline_operation(p_request_json);
    digest bytea := sha256(p_request);
BEGIN
    IF operation_name IS NULL OR public.admin_identity_source() IS DISTINCT FROM 'offline/' || session_user THEN
        RAISE EXCEPTION 'unrecognized offline identity' USING ERRCODE = '42501';
    END IF;
    IF public.admin_identity_reserve(identity, identity, operation_name, 1, digest, digest) = 'conflict' THEN
        RAISE EXCEPTION 'offline identity conflict' USING ERRCODE = '23505';
    END IF;
    UPDATE public.admin_identity_registry i
    SET route_key = 'world/' || (p_request_json->>'world_id'), claimant = session_user,
        provenance = i.provenance || jsonb_build_object(
            'request', p_request_json, 'canonical_hex', encode(p_request, 'hex'),
            'binding', public.admin_identity_digest_text(digest), 'writer_xact', pg_current_xact_id()::text)
    WHERE i.id = identity;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_bind_offline(bytea,jsonb) FROM PUBLIC;
CREATE OR REPLACE FUNCTION game_admin_offline_request(p_request bytea)
RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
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
       OR request-ARRAY['version','operation_id','world_id','operator','reason','action'] <> '{}'::jsonb
       OR request->'version' IS DISTINCT FROM '1'::jsonb
       OR request->>'operator' IS DISTINCT FROM session_user::text
       OR jsonb_typeof(request->'reason') IS DISTINCT FROM 'string'
       OR btrim(request->>'reason')=''
       OR octet_length(request->>'reason')>512
       OR request->>'reason' ~ '[[:cntrl:]]'
       OR COALESCE(request->>'world_id','') !~ '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'
       OR COALESCE(request->>'operation_id','') !~ '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$' THEN
        RAISE EXCEPTION 'invalid offline request identity or reason' USING ERRCODE='OA001';
    END IF;
    IF request#>>'{action,action}' IS DISTINCT FROM 'status' THEN
        PERFORM public.admin_identity_bind_offline(p_request, request);
    END IF;
    RETURN request;
END;
$$;

-- This also supplies the pre-World entry point for the CLI. Status keeps its
-- separate audit identity. Existing emergency routines still validate custody.
GRANT EXECUTE ON FUNCTION game_admin_offline_request(bytea) TO oteryn_game_offline_admin;

CREATE FUNCTION game_admin_offline_retained_ledger(p_request bytea)
RETURNS TABLE (agent_id text, canonical_request bytea, effects jsonb)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    request jsonb := public.game_admin_offline_request(p_request);
    identity uuid := (request->>'operation_id')::uuid;
BEGIN
    RETURN QUERY SELECT l.agent_id, l.canonical_request, l.effects
        FROM public.admin_command_ledger l
        WHERE l.ledger_id = identity AND l.request_id = identity AND l.admin_operation_id = identity
          AND l.agent_id = 'oteryn-game-ops' AND l.signer_key_id = 'oteryn-game-ops'
          AND l.admin_id = session_user AND l.canonical_request = p_request
          AND (l.operation = 'offline.world.status' AND request#>>'{action,action}' = 'status'
            OR public.admin_identity_check(identity, identity, l.operation, sha256(p_request)));
END;
$$;
REVOKE ALL ON FUNCTION game_admin_offline_retained_ledger(bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_offline_retained_ledger(bytea) TO oteryn_game_offline_admin;

-- Apply the evidence condition to legacy SELECT callers too. The CLI also
-- compares the returned bytes with its request before decoding a receipt.
CREATE FUNCTION admin_identity_offline_ledger_visible(
    p_logical uuid, p_delivery uuid, p_operation text, p_bytes bytea, p_operator text
) RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT p_operator = session_user AND public.admin_identity_source() = 'offline/' || session_user
       AND (p_operation = 'offline.world.status'
          OR public.admin_identity_check(p_logical, p_delivery, p_operation, sha256(p_bytes)))
$$;
REVOKE ALL ON FUNCTION admin_identity_offline_ledger_visible(uuid,uuid,text,bytea,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_identity_offline_ledger_visible(uuid,uuid,text,bytea,text)
    TO oteryn_game_offline_admin;

CREATE FUNCTION admin_identity_retained(p_logical uuid, p_delivery uuid)
RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT EXISTS (
        SELECT FROM public.admin_identity_registry i WHERE i.id = p_delivery
          AND public.admin_identity_check(p_logical, p_delivery, i.operation, i.intent_digest)
          AND i.provenance ? 'request'
    )
$$;
REVOKE ALL ON FUNCTION admin_identity_retained(uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_identity_retained(uuid,uuid)
    TO oteryn_game_runtime, oteryn_game_admin_agent, oteryn_game_offline_admin;

CREATE FUNCTION admin_identity_writer_evidence(p_logical uuid, p_delivery uuid)
RETURNS public.admin_identity_registry
LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    evidence public.admin_identity_registry;
BEGIN
    SELECT * INTO evidence FROM public.admin_identity_registry WHERE id = p_delivery;
    IF NOT public.admin_identity_check(p_logical, p_delivery, evidence.operation, evidence.intent_digest)
       OR NOT evidence.provenance ? 'request' THEN
        RAISE EXCEPTION 'no matching admin identity evidence' USING ERRCODE = '42501';
    END IF;
    RETURN evidence;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_writer_evidence(uuid,uuid) FROM PUBLIC;

-- Preserve the original candidate independently of the scheduling queue.
-- Recovery still has to establish what this candidate proves.
CREATE TABLE admin_identity_journal_evidence (
    id uuid PRIMARY KEY REFERENCES admin_identity_registry(id),
    body jsonb NOT NULL
);
REVOKE ALL ON admin_identity_journal_evidence FROM PUBLIC;
GRANT SELECT ON admin_identity_journal_evidence TO oteryn_game_control;

CREATE FUNCTION admin_identity_journal_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.body IS NOT NULL OR NOT public.admin_identity_bind_platform(
            NEW.request, NEW.agent_id, NEW.owner_epoch, NEW.binding)
           OR NEW.request->>'request_id' IS DISTINCT FROM NEW.request_id::text THEN
            RAISE EXCEPTION 'journal identity conflict'
                USING ERRCODE = '23505', CONSTRAINT = 'admin_command_claims_request_id_key';
        END IF;
    ELSE
        IF (NEW.request_id, NEW.request, NEW.agent_id, NEW.owner_epoch, NEW.binding)
            IS DISTINCT FROM (OLD.request_id, OLD.request, OLD.agent_id, OLD.owner_epoch, OLD.binding)
           OR (OLD.body IS NOT NULL AND OLD.body IS DISTINCT FROM NEW.body) THEN
            RAISE EXCEPTION 'journal identity or result is immutable' USING ERRCODE = '42501';
        END IF;
        IF OLD.body IS NULL AND NEW.body IS NOT NULL THEN
            PERFORM public.admin_identity_writer_evidence(
                (NEW.request->>'admin_operation_id')::uuid, NEW.request_id);
            IF NEW.body->>'request_id' IS DISTINCT FROM NEW.request_id::text
               OR NEW.body->>'admin_operation_id' IS DISTINCT FROM NEW.request->>'admin_operation_id'
               OR NEW.body->>'agent_id' IS DISTINCT FROM NEW.agent_id
               OR COALESCE(NEW.body->>'status', '') NOT IN
                    ('succeeded', 'failed', 'rejected', 'expired', 'cancelled')
               OR COALESCE(NEW.body->>'signature', '') !~ '^[A-Za-z0-9_-]{86}$' THEN
                RAISE EXCEPTION 'journal result does not match its delivery' USING ERRCODE = '42501';
            END IF;
            INSERT INTO public.admin_identity_journal_evidence(id, body)
            VALUES (NEW.request_id, NEW.body) ON CONFLICT DO NOTHING;
            IF NOT EXISTS (SELECT FROM public.admin_identity_journal_evidence
                           WHERE id = NEW.request_id AND body = NEW.body) THEN
                RAISE EXCEPTION 'journal result changes retained evidence' USING ERRCODE = '42501';
            END IF;
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_journal_guard() FROM PUBLIC;

CREATE FUNCTION admin_identity_claim_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    evidence public.admin_identity_registry
        := public.admin_identity_writer_evidence(NEW.operation_id, NEW.request_id);
BEGIN
    IF NEW.binding IS DISTINCT FROM evidence.provenance->>'binding' THEN
        RAISE EXCEPTION 'claim does not match the reserved request' USING ERRCODE = '42501';
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_claim_guard() FROM PUBLIC;

CREATE OR REPLACE FUNCTION game_admin_claim_command() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    logical uuid;
    delivery uuid;
    payload jsonb;
    binding text;
    evidence public.admin_identity_registry;
BEGIN
    IF TG_TABLE_NAME = 'admin_node_receipts' THEN
        logical := NEW.operation_id;
        delivery := NEW.request_id;
        payload := NEW.receipt;
        binding := NEW.binding;
        evidence := public.admin_identity_writer_evidence(logical, delivery);
        IF payload->>'operation_id' IS DISTINCT FROM logical::text
           OR payload->>'request_id' IS DISTINCT FROM delivery::text
           OR payload#>>'{result,operation}' IS DISTINCT FROM evidence.operation
           OR NOT EXISTS (
                SELECT FROM public.admin_command_ledger l
                WHERE l.ledger_id::text = payload->>'ledger_id'
                  AND l.request_id = delivery AND l.admin_operation_id = logical
                  AND l.operation = evidence.operation AND l.operation_version = evidence.operation_version
                  AND l.status = 'succeeded'
                  AND CASE WHEN evidence.source = 'platform' THEN
                      convert_from(l.canonical_request, 'UTF8')::jsonb = (evidence.provenance->'request') - 'signature'
                      ELSE encode(l.canonical_request, 'hex') = evidence.provenance->>'canonical_hex' END)
           OR evidence.provenance->>'writer_xact' IS DISTINCT FROM pg_current_xact_id_if_assigned()::text
           OR (evidence.source = 'platform' AND
               (evidence.operation NOT IN ('player.kick', 'world.state.set')
                OR (payload->'preview' IS DISTINCT FROM 'null'::jsonb)
                   IS DISTINCT FROM ((evidence.provenance #>> '{request,dry_run}')::boolean))) THEN
            RAISE EXCEPTION 'node receipt does not match the reserved command' USING ERRCODE = '42501';
        END IF;
    ELSE
        logical := NEW.admin_operation_id;
        payload := NEW.result;
        binding := NEW.params_digest;
        delivery := (payload->>'request_id')::uuid;
        evidence := public.admin_identity_writer_evidence(logical, delivery);
        IF evidence.source <> 'platform'
           OR payload->>'admin_operation_id' IS DISTINCT FROM logical::text
           OR payload->>'request_id' IS DISTINCT FROM delivery::text
           OR payload->>'agent_id' IS DISTINCT FROM evidence.claimant
           OR COALESCE(payload->>'status', '') NOT IN ('succeeded', 'failed', 'rejected', 'expired', 'cancelled')
           OR NOT COALESCE(pg_input_is_valid(payload->>'game_ledger_id', 'uuid'), false)
           OR (payload->>'status' = 'succeeded' AND
               COALESCE(jsonb_typeof(payload->'result'), 'null') = 'null'
               AND NOT ((evidence.provenance#>>'{request,dry_run}')::boolean
                        AND jsonb_typeof(payload->'dry_run_preview') = 'object'))
           OR COALESCE(payload->>'signature', '') !~ '^[A-Za-z0-9_-]{86}$' THEN
            RAISE EXCEPTION 'idempotency result does not match the reserved operation' USING ERRCODE = '42501';
        END IF;
    END IF;
    INSERT INTO public.admin_command_claims(operation_id, request_id, binding)
    VALUES (logical, delivery, binding);
    RETURN NEW;
END;
$$;

-- Diagnostic rows have their own type and generated identifier. They cannot
-- be read as command receipts or create claims on either incoming UUID.
CREATE TYPE admin_identity_diagnostic_status AS ENUM ('failed', 'rejected', 'expired', 'cancelled');
CREATE TABLE admin_identity_diagnostics (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    source text NOT NULL,
    status admin_identity_diagnostic_status NOT NULL,
    error_code text NOT NULL CHECK (error_code ~ '^ADM_[A-Z0-9_]+$'),
    observed_request jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
REVOKE ALL ON admin_identity_diagnostics FROM PUBLIC;
GRANT SELECT ON admin_identity_diagnostics TO oteryn_game_control;

CREATE FUNCTION admin_identity_record_diagnostic(
    p_status public.admin_identity_diagnostic_status, p_error_code text, p_request jsonb
) RETURNS uuid LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    INSERT INTO public.admin_identity_diagnostics(source, status, error_code, observed_request)
    VALUES (public.admin_identity_source(), p_status, p_error_code, p_request)
    RETURNING id
$$;
REVOKE ALL ON FUNCTION admin_identity_record_diagnostic(public.admin_identity_diagnostic_status,text,jsonb)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_identity_record_diagnostic(public.admin_identity_diagnostic_status,text,jsonb)
    TO oteryn_game_admin_agent;

CREATE FUNCTION admin_identity_ledger_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    principal text := public.admin_identity_source();
    request jsonb := convert_from(NEW.canonical_request, 'UTF8')::jsonb;
    evidence public.admin_identity_registry;
BEGIN
    IF principal = 'platform'
       AND NEW.status IN ('failed', 'rejected', 'expired', 'cancelled')
       AND NEW.effects = '[]'::jsonb AND NEW.error_code IS NOT NULL
       AND NOT EXISTS (
           SELECT FROM public.admin_effect_attempts a
           WHERE a.request_id = NEW.request_id AND a.operation_id = NEW.admin_operation_id
             AND a.state = 'no_effect' AND a.receipt->>'ledger_id' = NEW.ledger_id::text
             AND a.receipt->>'reason' = NEW.error_code)
       AND NOT EXISTS (
           SELECT FROM public.admin_idempotency i WHERE i.admin_operation_id = NEW.admin_operation_id
             AND i.result->>'request_id' = NEW.request_id::text
             AND i.result->>'game_ledger_id' = NEW.ledger_id::text) THEN
        PERFORM public.admin_identity_record_diagnostic(
            NEW.status::public.admin_identity_diagnostic_status, NEW.error_code, request);
        RETURN NULL;
    END IF;

    IF principal = 'offline/' || session_user AND NEW.operation = 'offline.world.status'
       AND request#>>'{action,action}' = 'status' AND request->>'operator' = session_user
       AND (NEW.ledger_id, NEW.request_id, NEW.admin_operation_id) =
           ROW((request->>'operation_id')::uuid, (request->>'operation_id')::uuid, (request->>'operation_id')::uuid)
       AND NEW.agent_id = 'oteryn-game-ops' AND NEW.signer_key_id = 'oteryn-game-ops' THEN
        RETURN NEW;
    END IF;

    evidence := public.admin_identity_writer_evidence(NEW.admin_operation_id, NEW.request_id);
    IF (NEW.operation, NEW.operation_version) IS DISTINCT FROM (evidence.operation, evidence.operation_version)
       OR (CASE WHEN principal = 'platform' THEN
            request IS DISTINCT FROM (evidence.provenance->'request') - 'signature'
            OR NEW.canonical_request IS DISTINCT FROM convert_to(public.admin_identity_canonical(request), 'UTF8')
            OR NEW.signer_key_id IS DISTINCT FROM request->>'signer_key_id'
            OR NEW.agent_id IS DISTINCT FROM evidence.claimant
            OR NEW.admin_id IS DISTINCT FROM request#>>'{actor,admin_id}'
            OR NEW.params_digest IS DISTINCT FROM public.admin_identity_digest_text(
                public.admin_identity_digest(request->'params'))
            OR NEW.risk_class IS DISTINCT FROM request->>'risk_class'
            OR NOT jsonb_strip_nulls(NEW.target) @> jsonb_strip_nulls(request->'target')
            OR (CASE WHEN pg_has_role(session_user, 'oteryn_game_runtime', 'USAGE') THEN
                evidence.operation NOT IN ('player.kick', 'world.state.set')
                OR NEW.status <> 'succeeded'
                OR evidence.provenance->>'writer_xact' IS DISTINCT FROM pg_current_xact_id_if_assigned()::text
              ELSE NOT EXISTS (
                  SELECT FROM public.admin_idempotency i WHERE i.admin_operation_id = NEW.admin_operation_id
                    AND i.result->>'request_id' = NEW.request_id::text
                    AND i.result->>'game_ledger_id' = NEW.ledger_id::text
                    AND i.result->>'status' = NEW.status
                  UNION ALL
                  SELECT FROM public.admin_effect_attempts a
                  WHERE a.request_id = NEW.request_id AND a.operation_id = NEW.admin_operation_id
                    AND a.state = 'no_effect' AND a.receipt->>'ledger_id' = NEW.ledger_id::text
                    AND a.receipt->>'reason' = NEW.error_code AND NEW.effects = '[]'::jsonb)
              END)
          ELSE
            encode(NEW.canonical_request, 'hex') IS DISTINCT FROM evidence.provenance->>'canonical_hex'
            OR NEW.params_digest IS DISTINCT FROM evidence.provenance->>'binding'
            OR NEW.agent_id <> 'oteryn-game-ops' OR NEW.signer_key_id <> 'oteryn-game-ops'
            OR NEW.admin_id <> session_user OR NEW.target->>'world_id' IS DISTINCT FROM request->>'world_id'
            OR evidence.provenance->>'writer_xact' IS DISTINCT FROM pg_current_xact_id_if_assigned()::text
          END) THEN
        RAISE EXCEPTION 'ledger entry does not match the reserved request' USING ERRCODE = '42501';
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_ledger_guard() FROM PUBLIC;

CREATE FUNCTION admin_identity_world_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    delivery uuid;
    evidence public.admin_identity_registry;
    request jsonb;
    previous_state text;
    previous_revision text;
    expected text;
    intended text;
BEGIN
    SELECT i.id INTO STRICT delivery FROM public.admin_identity_registry i
    WHERE (i.logical_id = NEW.revision OR i.id = NEW.revision)
      AND i.operation = 'world.state.set'
      AND i.provenance->>'writer_xact' = pg_current_xact_id_if_assigned()::text;
    evidence := public.admin_identity_writer_evidence(NEW.revision, delivery);
    request := evidence.provenance->'request';

    IF TG_OP = 'UPDATE' THEN
        IF OLD.world_id IS DISTINCT FROM NEW.world_id THEN
            RAISE EXCEPTION 'cannot move an admission row' USING ERRCODE = '42501';
        END IF;
        previous_state := OLD.state;
        previous_revision := OLD.revision::text;
    ELSE
        SELECT state, revision::text INTO previous_state, previous_revision
        FROM public.admin_world_admission WHERE world_id = NEW.world_id FOR UPDATE;
    END IF;

    IF evidence.source = 'platform' THEN
        expected := request#>>'{params,expected_revision}';
        intended := request#>>'{params,state}';
        IF request#>>'{target,world_id}' IS DISTINCT FROM NEW.world_id::text
           OR request->>'kind' <> 'command' OR request->>'dry_run' <> 'false' THEN
            RAISE EXCEPTION 'World transition is outside the request' USING ERRCODE = '42501';
        END IF;
    ELSE
        expected := request#>>'{action,expected_revision}';
        intended := CASE request#>>'{action,enabled}' WHEN 'true' THEN 'maintenance' WHEN 'false' THEN 'open' END;
        IF request->>'world_id' IS DISTINCT FROM NEW.world_id::text
           OR (intended = 'maintenance' AND previous_state = 'closed')
           OR (intended = 'open' AND previous_state IS DISTINCT FROM 'maintenance')
           OR expected IS NULL THEN
            RAISE EXCEPTION 'offline World transition is outside the request' USING ERRCODE = '42501';
        END IF;
    END IF;
    IF NEW.state IS DISTINCT FROM intended OR NEW.revision::text = previous_revision
       OR EXISTS (SELECT FROM public.admin_command_claims WHERE operation_id = NEW.revision)
       OR (expected IS NOT NULL AND expected <> COALESCE(previous_revision, '0')) THEN
        RAISE EXCEPTION 'World transition differs from the reserved revision or state' USING ERRCODE = '42501';
    END IF;
    RETURN NEW;
EXCEPTION WHEN no_data_found OR too_many_rows THEN
    RAISE EXCEPTION 'World transition requires one current request' USING ERRCODE = '42501';
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_world_guard() FROM PUBLIC;

CREATE FUNCTION admin_identity_attempt_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    evidence public.admin_identity_registry;
BEGIN
    IF TG_TABLE_NAME = 'admin_effect_commands' THEN
        SELECT * INTO evidence FROM public.admin_identity_registry WHERE id = NEW.operation_id;
        IF evidence.state IS DISTINCT FROM 'reserved' OR evidence.role <> 'logical'
           OR evidence.source IS DISTINCT FROM public.admin_identity_source()
           OR evidence.route_key IS DISTINCT FROM NEW.route
           OR NEW.intent_digest IS DISTINCT FROM public.admin_identity_digest_text(evidence.intent_digest)
           OR NEW.issuer IS DISTINCT FROM ('platform/' || (
                SELECT environment FROM public.admin_effect_authority WHERE singleton)) THEN
            RAISE EXCEPTION 'unreserved effect command' USING ERRCODE = '42501';
        END IF;
    ELSE
        evidence := public.admin_identity_writer_evidence(NEW.operation_id, NEW.request_id);
        IF (NEW.agent_id, NEW.owner_epoch, NEW.envelope) IS DISTINCT FROM
                (evidence.claimant, evidence.claimant_epoch, evidence.provenance->'request')
           OR (TG_OP = 'UPDATE' AND
               (NEW.operation_id, NEW.request_id) IS DISTINCT FROM (OLD.operation_id, OLD.request_id))
           OR (NEW.state = 'committed' AND
               (NEW.receipt->>'request_id', COALESCE(NEW.receipt->>'operation_id', NEW.receipt->>'admin_operation_id'))
               IS DISTINCT FROM (NEW.request_id::text, NEW.operation_id::text))
           OR (NEW.state = 'committed' AND NOT EXISTS (
                SELECT FROM public.admin_node_receipts r
                WHERE (r.operation_id, r.request_id, r.receipt) = (NEW.operation_id, NEW.request_id, NEW.receipt)
                UNION ALL
                SELECT FROM public.admin_idempotency i
                WHERE i.admin_operation_id = NEW.operation_id AND i.result = NEW.receipt)
               AND (NEW.envelope->>'dry_run' = 'true'
                   AND NEW.receipt->>'status' = 'succeeded'
                   AND jsonb_typeof(NEW.receipt->'dry_run_preview') = 'object'
                   AND COALESCE(NEW.receipt->>'signature', '') ~ '^[A-Za-z0-9_-]{86}$'
                   AND NEW.receipt->>'agent_id' = NEW.agent_id
                   AND pg_has_role(session_user, 'oteryn_game_admin_agent', 'USAGE')) IS NOT TRUE) THEN
            RAISE EXCEPTION 'attempt does not match the reserved delivery' USING ERRCODE = '42501';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_attempt_guard() FROM PUBLIC;

CREATE OR REPLACE FUNCTION game_admin_set_effect_owner(p_route text, p_agent text, p_epoch bigint)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF NOT EXISTS (SELECT FROM public.admin_effect_authority WHERE singleton AND revision > 0 FOR SHARE) THEN
        RETURN false;
    END IF;
    INSERT INTO public.admin_effect_owners AS owner(route, agent_id, owner_epoch)
    VALUES (p_route, p_agent, p_epoch)
    ON CONFLICT (route) DO UPDATE SET agent_id = excluded.agent_id, owner_epoch = excluded.owner_epoch
    WHERE owner.owner_epoch < excluded.owner_epoch;
    RETURN FOUND;
END;
$$;

CREATE OR REPLACE FUNCTION game_admin_register_effect_attempt(
    p_request jsonb, p_digest text, p_agent text, p_epoch bigint
) RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    environment text;
    bound_route text := COALESCE('world/' || (p_request#>>'{target,world_id}'), 'global');
    logical_id uuid := (p_request->>'admin_operation_id')::uuid;
    delivery_id uuid := (p_request->>'request_id')::uuid;
    holder public.admin_effect_owners;
    attempt public.admin_effect_attempts;
BEGIN
    SELECT a.environment INTO environment FROM public.admin_effect_authority a WHERE singleton FOR SHARE;
    IF environment IS NULL THEN RETURN 'disabled'; END IF;
    IF p_request->>'kind' IS DISTINCT FROM 'command'
       OR p_digest IS DISTINCT FROM public.admin_identity_digest_text(public.admin_identity_intent(p_request)) THEN
        RETURN 'conflict';
    END IF;
    SELECT * INTO holder FROM public.admin_effect_owners o WHERE o.route = bound_route FOR SHARE;
    IF NOT FOUND OR (holder.agent_id, holder.owner_epoch) IS DISTINCT FROM (p_agent, p_epoch) THEN
        RETURN 'superseded';
    END IF;
    PERFORM public.admin_identity_lock(logical_id, delivery_id);
    SELECT * INTO attempt FROM public.admin_effect_attempts WHERE request_id = delivery_id;
    IF FOUND THEN
        IF NOT public.admin_identity_check(logical_id, delivery_id, p_request->>'operation',
                       public.admin_identity_intent(p_request))
           OR (attempt.envelope, attempt.agent_id, attempt.owner_epoch) IS DISTINCT FROM (p_request, p_agent, p_epoch)
           OR attempt.state = 'no_effect' THEN
            RETURN 'conflict';
        END IF;
        RETURN 'registered';
    END IF;
    IF EXISTS (SELECT FROM public.admin_effect_attempts
               WHERE operation_id = logical_id AND state IN ('pending', 'committed'))
       OR NOT public.admin_identity_bind_platform(p_request, p_agent, p_epoch, NULL) THEN
        RETURN 'conflict';
    END IF;
    INSERT INTO public.admin_effect_commands(operation_id, issuer, route, intent_digest)
    VALUES (logical_id, 'platform/' || environment, bound_route, p_digest) ON CONFLICT DO NOTHING;
    INSERT INTO public.admin_effect_attempts(request_id, operation_id, agent_id, owner_epoch, envelope)
    VALUES (delivery_id, logical_id, p_agent, p_epoch, p_request);
    RETURN 'registered';
END;
$$;

CREATE OR REPLACE FUNCTION game_admin_lock_effect_attempt(p_request jsonb, p_agent text)
RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    authority_revision bigint;
    logical uuid := (p_request->>'admin_operation_id')::uuid;
    delivery uuid := (p_request->>'request_id')::uuid;
    bound_route text := COALESCE('world/' || (p_request#>>'{target,world_id}'), 'global');
    holder public.admin_effect_owners;
    attempt public.admin_effect_attempts;
    evidence public.admin_identity_registry;
BEGIN
    SELECT revision INTO STRICT authority_revision FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    IF authority_revision > 0 THEN
        SELECT * INTO holder FROM public.admin_effect_owners WHERE route = bound_route FOR SHARE;
        IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent THEN RETURN 'superseded'; END IF;
    END IF;
    PERFORM public.admin_identity_lock(logical, delivery);
    SELECT * INTO evidence FROM public.admin_identity_registry WHERE id = delivery;
    IF NOT public.admin_identity_check(logical, delivery, p_request->>'operation',
                   public.admin_identity_intent(p_request))
       OR (evidence.provenance->'request', evidence.claimant, evidence.route_key)
          IS DISTINCT FROM (p_request, p_agent, bound_route) THEN
        RETURN 'conflict';
    END IF;
    IF authority_revision > 0 THEN
        PERFORM FROM public.admin_effect_commands WHERE operation_id = logical FOR KEY SHARE;
        SELECT * INTO attempt FROM public.admin_effect_attempts WHERE request_id = delivery FOR UPDATE;
        IF NOT FOUND OR attempt.envelope IS DISTINCT FROM p_request OR attempt.agent_id <> p_agent THEN
            RETURN 'conflict';
        END IF;
        IF attempt.owner_epoch <> holder.owner_epoch THEN RETURN 'superseded'; END IF;
        IF attempt.state = 'no_effect' THEN RETURN 'conflict'; END IF;
    END IF;
    UPDATE public.admin_identity_registry
    SET provenance = provenance || jsonb_build_object('writer_xact', pg_current_xact_id()::text)
    WHERE id = delivery;
    IF authority_revision = 0 THEN RETURN 'disabled'; END IF;
    RETURN CASE attempt.state WHEN 'committed' THEN 'recorded' ELSE 'registered' END;
END;
$$;
CREATE OR REPLACE FUNCTION game_admin_resolve_effect_attempt(
    p_issuer text, p_operation uuid, p_intent text, p_previous_request uuid,
    p_agent text, p_epoch bigint, p_close_reason text, p_local boolean
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    route_key text;
    holder public.admin_effect_owners;
    command public.admin_effect_commands;
    attempt public.admin_effect_attempts;
BEGIN
    PERFORM FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    SELECT route INTO route_key FROM public.admin_effect_commands
    WHERE operation_id = p_operation AND issuer = p_issuer AND intent_digest = p_intent;
    IF NOT FOUND THEN RETURN NULL; END IF;
    SELECT * INTO holder FROM public.admin_effect_owners WHERE route = route_key FOR SHARE;
    IF NOT FOUND OR holder.agent_id IS DISTINCT FROM p_agent OR holder.owner_epoch IS DISTINCT FROM p_epoch THEN
        RETURN NULL;
    END IF;
    PERFORM public.admin_identity_lock(p_operation, p_previous_request);
    SELECT * INTO STRICT command FROM public.admin_effect_commands WHERE operation_id = p_operation FOR UPDATE;
    SELECT * INTO attempt FROM public.admin_effect_attempts
    WHERE request_id = p_previous_request AND operation_id = p_operation FOR UPDATE;
    IF NOT FOUND OR attempt.owner_epoch > holder.owner_epoch THEN RETURN NULL; END IF;
    IF command.route IS DISTINCT FROM route_key
       OR NOT public.admin_identity_check(p_operation, p_previous_request, attempt.envelope->>'operation',
                  public.admin_identity_intent(attempt.envelope)) THEN RETURN NULL; END IF;

    -- The same attempt row lock fences writers. Activated effects cannot commit
    -- after their expiry, even if execution began before this recovery read.
    IF p_local AND p_close_reason IS NULL AND attempt.state = 'pending'
        AND clock_timestamp() >= (attempt.envelope->>'expires_at')::timestamptz THEN
        p_close_reason := 'ADM_EXPIRED';
    END IF;
    IF attempt.state = 'pending' AND p_close_reason IS NOT NULL THEN
        IF attempt.owner_epoch < holder.owner_epoch THEN
            p_close_reason := 'ADM_AGENT_SUPERSEDED';
        ELSIF attempt.agent_id IS DISTINCT FROM p_agent OR (NOT p_local AND p_close_reason NOT IN (
            'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
            'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
        )) THEN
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

-- Hold a stable legacy snapshot through import and trigger installation.
LOCK TABLE admin_command_claims, admin_command_ledger, admin_node_receipts, admin_idempotency,
    admin_result_delivery, admin_effect_commands, admin_effect_attempts, admin_world_admission
    IN SHARE ROW EXCLUSIVE MODE;

CREATE FUNCTION admin_identity_parse_request(p_request bytea) RETURNS jsonb
LANGUAGE plpgsql IMMUTABLE STRICT SET search_path = pg_catalog AS $$
BEGIN
    RETURN convert_from(p_request, 'UTF8')::jsonb;
EXCEPTION WHEN data_exception THEN
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_parse_request(bytea) FROM PUBLIC;

-- Keep import read-only until the classification is complete. Raw ledger
-- fields and legacy binding strings can occupy IDs but never supply a signature.
CREATE TEMP TABLE admin_identity_import ON COMMIT DROP AS
WITH observations AS (
    SELECT operation_id AS logical, request_id AS delivery, 'claim' AS kind,
        NULL::jsonb AS request, binding, NULL::text AS source, NULL::text AS route,
        NULL::text AS operation, NULL::int AS version, NULL::bytea AS intent,
        NULL::bytea AS fingerprint, NULL::text AS claimant, NULL::bigint AS epoch,
        NULL::text AS canonical_hex, true AS consistent
    FROM admin_command_claims
    UNION ALL
    SELECT r.operation_id, r.request_id, 'node_receipt', NULL, r.binding, NULL, NULL,
        r.receipt#>>'{result,operation}', NULL, NULL, NULL, NULL, NULL, NULL,
        (r.receipt->>'operation_id', r.receipt->>'request_id') =
        (r.operation_id::text, r.request_id::text)
    FROM admin_node_receipts r
    UNION ALL
    SELECT i.admin_operation_id, CASE WHEN pg_input_is_valid(i.result->>'request_id', 'uuid')
        THEN (i.result->>'request_id')::uuid END, 'idempotency', NULL, i.params_digest, 'platform', NULL,
        NULL, NULL, NULL, NULL, NULL, NULL, NULL,
        i.result->>'admin_operation_id' = i.admin_operation_id::text
    FROM admin_idempotency i
    UNION ALL
    SELECT l.admin_operation_id, l.request_id, 'ledger', request, NULL,
        CASE WHEN offline THEN 'offline/' || l.admin_id
             WHEN request->>'contract' = 'oteryn.admin-control.v1' THEN 'platform' END,
        CASE WHEN offline THEN 'world/' || (request->>'world_id')
             WHEN request->>'contract' = 'oteryn.admin-control.v1'
             THEN COALESCE('world/' || (request#>>'{target,world_id}'), 'global') END,
        l.operation, l.operation_version,
        CASE WHEN offline THEN sha256(l.canonical_request)
             WHEN request->>'contract' = 'oteryn.admin-control.v1' AND c.operation_id IS NOT NULL
             THEN public.admin_identity_intent(request) END,
        CASE WHEN offline AND c.operation_id IS NOT NULL THEN sha256(l.canonical_request) END,
        CASE WHEN offline AND c.operation_id IS NOT NULL THEN l.admin_id END, NULL,
        CASE WHEN offline THEN encode(l.canonical_request, 'hex') END,
        CASE WHEN offline THEN request->>'operator' = l.admin_id AND l.request_id = l.admin_operation_id
            AND request->>'operation_id' = l.admin_operation_id::text
            AND public.admin_identity_offline_operation(request) = l.operation AND l.operation_version = 1
            AND public.admin_identity_digest_text(sha256(l.canonical_request)) = l.params_digest
            AND (c.operation_id IS NULL OR c.binding = l.params_digest)
        ELSE (request->>'request_id', request->>'admin_operation_id', request->>'operation', request->>'operation_version') =
             (l.request_id::text, l.admin_operation_id::text, l.operation, l.operation_version::text) END
    FROM admin_command_ledger l
    CROSS JOIN LATERAL (SELECT public.admin_identity_parse_request(l.canonical_request) AS request,
        l.agent_id = 'oteryn-game-ops' AND l.signer_key_id = 'oteryn-game-ops' AS offline) decoded
    LEFT JOIN admin_command_claims c ON (c.operation_id, c.request_id) = (l.admin_operation_id, l.request_id)
    WHERE l.operation <> 'offline.world.status'
    UNION ALL
    SELECT c.operation_id, NULL, 'effect_command', NULL, NULL, 'platform', c.route,
        NULL, NULL, NULL, NULL, NULL, NULL, NULL, c.issuer LIKE 'platform/%'
    FROM admin_effect_commands c
    UNION ALL
    SELECT a.operation_id, a.request_id, 'effect_attempt', a.envelope, NULL, 'platform', c.route,
        CASE WHEN valid THEN a.envelope->>'operation' END,
        CASE WHEN valid THEN (a.envelope->>'operation_version')::int END,
        CASE WHEN valid THEN public.admin_identity_intent(a.envelope) END,
        CASE WHEN valid AND a.agent_id <> '' AND a.owner_epoch > 0 THEN public.admin_identity_digest(a.envelope) END,
        NULLIF(a.agent_id, ''), NULLIF(a.owner_epoch, 0), NULL,
        (NOT valid OR c.intent_digest = public.admin_identity_digest_text(public.admin_identity_intent(a.envelope)))
        AND c.route = COALESCE('world/' || (a.envelope#>>'{target,world_id}'), 'global')
    FROM admin_effect_attempts a JOIN admin_effect_commands c USING (operation_id)
    CROSS JOIN LATERAL (SELECT public.admin_identity_platform_request(a.envelope, a.operation_id, a.request_id) AS valid) checked
    UNION ALL
    SELECT logical_id, d.request_id, 'journal', d.request, d.binding, 'platform',
        CASE WHEN valid THEN COALESCE('world/' || (d.request#>>'{target,world_id}'), 'global') END,
        CASE WHEN valid THEN d.request->>'operation' END,
        CASE WHEN valid THEN (d.request->>'operation_version')::int END,
        CASE WHEN valid THEN public.admin_identity_intent(d.request) END,
        CASE WHEN valid AND d.owner_epoch > 0 AND d.agent_id <> '' THEN public.admin_identity_digest(d.request) END,
        NULLIF(d.agent_id, ''), NULLIF(d.owner_epoch, 0), NULL,
        logical_id IS NOT NULL AND (d.body IS NULL OR
            (d.body->>'request_id', d.body->>'admin_operation_id', d.body->>'agent_id') =
            (d.request_id::text, logical_id::text, d.agent_id))
    FROM admin_result_delivery d
    CROSS JOIN LATERAL (SELECT CASE WHEN pg_input_is_valid(d.request->>'admin_operation_id', 'uuid')
        THEN (d.request->>'admin_operation_id')::uuid END AS logical_id) ids
    CROSS JOIN LATERAL (SELECT public.admin_identity_platform_request(d.request, logical_id, d.request_id) AS valid) checked
    UNION ALL
    SELECT revision, NULL, 'world_admission', NULL, NULL, NULL, 'world/' || world_id,
        'world.state.set', NULL, NULL, NULL, NULL, NULL, NULL, true
    FROM admin_world_admission
)
SELECT * FROM observations;

WITH RECURSIVE evidence AS (
    SELECT id, o.*, CASE WHEN id = logical THEN 'logical' ELSE 'delivery' END AS role
    FROM admin_identity_import o
    CROSS JOIN LATERAL (VALUES (logical), (CASE WHEN delivery IS DISTINCT FROM logical THEN delivery END)) AS keys(id)
    WHERE id IS NOT NULL
), by_id AS (
    SELECT id, min(role) AS role, min(logical::text)::uuid AS logical,
        min(source) AS source, min(route) AS route, min(operation) AS operation, min(version) AS version,
        min(encode(intent, 'hex')) AS intent_hex,
        min(encode(fingerprint, 'hex')) FILTER (WHERE id = delivery) AS fingerprint_hex,
        min(claimant) FILTER (WHERE id = delivery AND fingerprint IS NOT NULL) AS claimant,
        min(epoch) FILTER (WHERE id = delivery AND fingerprint IS NOT NULL) AS epoch,
        min(binding) FILTER (WHERE id = delivery) AS binding,
        min(canonical_hex) FILTER (WHERE id = delivery) AS canonical_hex,
        (array_agg(request ORDER BY kind) FILTER (WHERE id = delivery AND fingerprint IS NOT NULL))[1] AS request,
        bool_or(fingerprint IS NOT NULL) AS proven,
        (NOT bool_and(consistent IS TRUE)
         OR count(DISTINCT role) > 1 OR count(DISTINCT logical) > 1
         OR count(DISTINCT source) > 1 OR count(DISTINCT route) > 1
         OR count(DISTINCT operation) > 1 OR count(DISTINCT version) > 1 OR count(DISTINCT intent) > 1
         OR count(DISTINCT fingerprint) FILTER (WHERE id = delivery) > 1
         OR count(DISTINCT request - 'signature') FILTER (WHERE id = delivery AND request IS NOT NULL) > 1
         OR count(DISTINCT (claimant, epoch)) FILTER (WHERE id = delivery AND fingerprint IS NOT NULL) > 1
         OR count(DISTINCT binding) FILTER (WHERE id = delivery) > 1) AS ambiguous,
        jsonb_agg(DISTINCT jsonb_strip_nulls(jsonb_build_object(
            'surface', kind, 'logical_id', logical, 'delivery_id', delivery, 'source', source,
            'route', route, 'operation', operation, 'version', version, 'intent', encode(intent, 'hex'),
            'fingerprint', encode(fingerprint, 'hex'), 'claimant', claimant, 'epoch', epoch,
            'legacy_binding', binding, 'consistent', consistent))) AS observations
    FROM evidence GROUP BY id
), live_pairs AS (
    SELECT DISTINCT logical, delivery FROM admin_identity_import WHERE logical <> delivery
), quarantine(id) AS (
    SELECT id FROM by_id WHERE ambiguous
    UNION
    SELECT CASE WHEN p.logical = q.id THEN p.delivery ELSE p.logical END
    FROM quarantine q JOIN live_pairs p ON q.id IN (p.logical, p.delivery)
), imported AS (
    INSERT INTO admin_identity_registry
        (id, role, source, route_key, operation, operation_version, intent_digest,
         envelope_fingerprint, claimant, claimant_epoch, logical_id, state, provenance)
    SELECT i.id, CASE WHEN q.id IS NOT NULL THEN 'logical' ELSE i.role END,
        CASE WHEN q.id IS NULL THEN i.source END, CASE WHEN q.id IS NULL THEN i.route END,
        CASE WHEN q.id IS NULL THEN i.operation END, CASE WHEN q.id IS NULL THEN i.version END,
        CASE WHEN q.id IS NULL THEN decode(i.intent_hex, 'hex') END,
        CASE WHEN q.id IS NULL THEN decode(i.fingerprint_hex, 'hex') END,
        CASE WHEN q.id IS NULL THEN i.claimant END, CASE WHEN q.id IS NULL THEN i.epoch END,
        CASE WHEN q.id IS NULL AND i.role = 'delivery' THEN i.logical END,
        CASE WHEN q.id IS NOT NULL THEN 'quarantined'
             WHEN i.proven THEN 'reserved' ELSE 'occupied_evidence_only' END,
        jsonb_build_object('import', i.observations) ||
        CASE WHEN q.id IS NULL AND i.proven THEN jsonb_strip_nulls(jsonb_build_object(
            'request', i.request, 'binding', i.binding, 'canonical_hex', i.canonical_hex)) ELSE '{}'::jsonb END
    FROM by_id i LEFT JOIN quarantine q USING (id)
    RETURNING id, state, provenance
)
INSERT INTO admin_identity_import_report(id, state, evidence)
SELECT id, state, provenance->'import' FROM imported WHERE state <> 'reserved';

INSERT INTO public.admin_identity_journal_evidence(id, body)
SELECT d.request_id, d.body FROM admin_result_delivery d
JOIN admin_identity_registry i ON i.id = d.request_id AND i.claimant = d.agent_id
WHERE d.body IS NOT NULL AND i.state = 'reserved';

ALTER TABLE admin_command_ledger ENABLE ROW LEVEL SECURITY;
CREATE POLICY admin_identity_control_ledger_read ON admin_command_ledger
    FOR SELECT TO oteryn_game_control USING (true);
CREATE POLICY admin_identity_offline_ledger_read ON admin_command_ledger
    FOR SELECT TO oteryn_game_offline_admin USING (
        agent_id = 'oteryn-game-ops' AND signer_key_id = 'oteryn-game-ops'
        AND public.admin_identity_offline_ledger_visible(
            admin_operation_id, request_id, operation, canonical_request, admin_id));
CREATE POLICY admin_identity_ledger_insert ON admin_command_ledger
    FOR INSERT TO oteryn_game_admin_agent, oteryn_game_runtime WITH CHECK (true);

ALTER TABLE admin_node_receipts ENABLE ROW LEVEL SECURITY;
CREATE POLICY admin_identity_control_receipt_read ON admin_node_receipts
    FOR SELECT TO oteryn_game_control USING (true);
CREATE POLICY admin_identity_receipt_read ON admin_node_receipts
    FOR SELECT TO oteryn_game_runtime, oteryn_game_admin_agent, oteryn_game_offline_admin
    USING (public.admin_identity_retained(operation_id, request_id));
CREATE POLICY admin_identity_receipt_insert ON admin_node_receipts
    FOR INSERT TO oteryn_game_runtime WITH CHECK (true);

ALTER TABLE admin_idempotency ENABLE ROW LEVEL SECURITY;
CREATE POLICY admin_identity_control_idempotency_read ON admin_idempotency
    FOR SELECT TO oteryn_game_control USING (true);
CREATE POLICY admin_identity_idempotency_read ON admin_idempotency
    FOR SELECT TO oteryn_game_admin_agent USING (
        CASE WHEN pg_input_is_valid(result->>'request_id', 'uuid') THEN
            public.admin_identity_retained(admin_operation_id, (result->>'request_id')::uuid)
        ELSE false END);
CREATE POLICY admin_identity_idempotency_insert ON admin_idempotency
    FOR INSERT TO oteryn_game_admin_agent WITH CHECK (true);

CREATE TRIGGER admin_identity_claim_guard BEFORE INSERT ON admin_command_claims
    FOR EACH ROW EXECUTE FUNCTION admin_identity_claim_guard();
CREATE TRIGGER admin_identity_ledger_guard BEFORE INSERT ON admin_command_ledger
    FOR EACH ROW EXECUTE FUNCTION admin_identity_ledger_guard();
CREATE TRIGGER admin_identity_journal_guard BEFORE INSERT OR UPDATE ON admin_result_delivery
    FOR EACH ROW EXECUTE FUNCTION admin_identity_journal_guard();
CREATE TRIGGER admin_identity_world_guard BEFORE INSERT OR UPDATE ON admin_world_admission
    FOR EACH ROW EXECUTE FUNCTION admin_identity_world_guard();
CREATE TRIGGER admin_identity_command_guard BEFORE INSERT OR UPDATE ON admin_effect_commands
    FOR EACH ROW EXECUTE FUNCTION admin_identity_attempt_guard();
CREATE TRIGGER admin_identity_attempt_guard BEFORE INSERT OR UPDATE ON admin_effect_attempts
    FOR EACH ROW EXECUTE FUNCTION admin_identity_attempt_guard();

-- These protected fields remain at their defaults throughout TBD-1.
-- Cutover must independently seal ingress and attest the drained readiness.
ALTER TABLE admin_effect_authority
    ADD COLUMN drained boolean NOT NULL DEFAULT true,
    ADD COLUMN sealed_at timestamptz,
    ADD COLUMN cutover_ready boolean NOT NULL DEFAULT false;

CREATE FUNCTION admin_install_revision_one(p_environment text, p_grants jsonb)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    snapshot public.admin_effect_authority;
BEGIN
    LOCK TABLE public.admin_effect_authority IN ACCESS EXCLUSIVE MODE;
    SELECT * INTO STRICT snapshot FROM public.admin_effect_authority WHERE singleton FOR UPDATE;
    IF snapshot.revision <> 0 OR NOT snapshot.drained OR snapshot.sealed_at IS NULL
       OR NOT snapshot.cutover_ready OR COALESCE(p_environment, '') = ''
       OR jsonb_typeof(p_grants) IS DISTINCT FROM 'array' THEN
        RETURN false;
    END IF;
    IF EXISTS (
        SELECT FROM jsonb_array_elements(p_grants) g(grant_entry)
        WHERE jsonb_typeof(grant_entry) <> 'object'
           OR COALESCE(grant_entry->>'admin_id', '') = ''
           OR COALESCE(grant_entry->>'permission', '') = ''
           OR COALESCE(grant_entry->>'operation', '') = ''
           OR jsonb_typeof(grant_entry->'version') IS DISTINCT FROM 'number'
           OR jsonb_typeof(grant_entry->'target') IS DISTINCT FROM 'object'
    ) THEN
        RETURN false;
    END IF;
    ALTER TABLE public.admin_effect_authority
        DROP CONSTRAINT admin_effect_authority_revision_check,
        DROP CONSTRAINT admin_effect_authority_environment_check,
        DROP CONSTRAINT admin_effect_authority_grants_check,
        ADD CHECK (revision IN (0, 1)),
        ADD CHECK (revision = 0 OR (environment IS NOT NULL AND jsonb_typeof(grants) = 'array'));
    UPDATE public.admin_effect_authority
    SET revision = 1, environment = p_environment, grants = p_grants
    WHERE singleton;
    RETURN true;
END;
$$;

-- Remove explicit default grants as well as PUBLIC. At TBD-1 the owner is the
-- only role with any ACL entry, regardless of the deployment role hierarchy.
DO $$
DECLARE
    grantee oid;
BEGIN
    REVOKE EXECUTE ON FUNCTION admin_install_revision_one(text,jsonb) FROM PUBLIC;
    FOR grantee IN
        SELECT DISTINCT acl.grantee FROM pg_proc proc
        CROSS JOIN LATERAL aclexplode(proc.proacl) acl
        WHERE proc.oid = 'admin_install_revision_one(text,jsonb)'::regprocedure
          AND acl.grantee NOT IN (0, proc.proowner)
    LOOP
        EXECUTE format('REVOKE EXECUTE ON FUNCTION admin_install_revision_one(text,jsonb) FROM %I CASCADE',
                       pg_get_userbyid(grantee));
    END LOOP;
END;
$$;
