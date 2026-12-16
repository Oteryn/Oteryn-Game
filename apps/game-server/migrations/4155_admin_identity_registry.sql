-- Reserve operation and delivery identities across the current journal, effect
-- and offline executor. Authority activation and conflict receipts remain owned
-- by the existing writers.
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
        WHEN pg_has_role(session_user, 'oteryn_game_offline_executor', 'USAGE')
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

CREATE FUNCTION admin_identity_reserve_for(
    principal text,
    p_logical_id uuid, p_delivery_id uuid, p_operation text, p_operation_version int,
    p_intent_digest bytea, p_envelope_fingerprint bytea
) RETURNS text
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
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

REVOKE ALL ON FUNCTION admin_identity_reserve_for(text,uuid,uuid,text,int,bytea,bytea) FROM PUBLIC;

CREATE FUNCTION admin_identity_reserve(uuid,uuid,text,int,bytea,bytea)
RETURNS text LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT public.admin_identity_reserve_for(public.admin_identity_source(),$1,$2,$3,$4,$5,$6)
$$;

REVOKE ALL ON FUNCTION admin_identity_source(), admin_identity_lock(uuid,uuid),
    admin_identity_reserve(uuid,uuid,text,int,bytea,bytea)
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_identity_reserve(uuid,uuid,text,int,bytea,bytea)
    TO oteryn_game_admin_agent;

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

REVOKE ALL ON FUNCTION admin_identity_canonical(jsonb), admin_identity_digest(jsonb),
    admin_identity_digest_text(bytea), admin_identity_intent(jsonb), admin_identity_platform_request(jsonb,uuid,uuid) FROM PUBLIC;
-- An executor acts for a deployment-bound operator. Keep 3689's executor,
-- deployment and actor checks ahead of reservation. Status remains observational.
DO $migration$
DECLARE
    body text := pg_get_functiondef('game_admin_offline_request(bytea)'::regprocedure);
    anchor text := '    RETURN request;';
BEGIN
    IF strpos(body, anchor) = 0 THEN RAISE EXCEPTION 'missing offline request return'; END IF;
    EXECUTE replace(body, anchor, $arm$
    IF public.admin_identity_offline_operation(request) IS NOT NULL THEN
        IF public.admin_identity_reserve_for('offline/' || (request->>'operator'),(request->>'operation_id')::uuid,
              (request->>'operation_id')::uuid, public.admin_identity_offline_operation(request),
              1, sha256(p_request), sha256(p_request)) = 'conflict' THEN
            RAISE EXCEPTION 'offline operation identity conflict' USING ERRCODE = '23505';
        END IF;
        UPDATE public.admin_identity_registry SET
            route_key = 'world/' || (request->>'world_id'), claimant = session_user,
            provenance = provenance || jsonb_build_object('request', request,
                'canonical_hex', encode(p_request, 'hex'))
        WHERE id = (request->>'operation_id')::uuid;
    END IF;
    RETURN request;$arm$);
END $migration$;

-- An attempt and its delivery journal must agree on the original payload.
-- Reserve only rows actually inserted, after ON CONFLICT arbitration.
CREATE FUNCTION admin_identity_platform_insert() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    payload jsonb;
    logical uuid;
    delivery uuid := NEW.request_id;
    bound_route text;
    prior public.admin_identity_registry;
    digest bytea;
    fingerprint bytea;
    journal_binding text;
    conflict_code text := CASE WHEN TG_TABLE_NAME='admin_effect_attempts' THEN 'OI001' ELSE '23505' END;
BEGIN
    IF TG_TABLE_NAME = 'admin_effect_attempts' THEN
        payload := NEW.envelope;
        logical := NEW.operation_id;
    ELSE
        payload := NEW.request;
        journal_binding := NEW.binding;
        logical := (payload->>'admin_operation_id')::uuid;
    END IF;
    -- The active command owner also accepts compact, already-qualified
    -- requests. Keep their stored intent separate from a signed journal.
    IF public.admin_identity_platform_request(payload,logical,delivery) THEN
        digest := public.admin_identity_intent(payload);
    ELSIF TG_TABLE_NAME='admin_effect_attempts' AND NOT (payload ? 'contract') THEN
        SELECT sha256(convert_to(c.intent_digest,'UTF8')) INTO STRICT digest
        FROM public.admin_effect_commands c WHERE c.operation_id=logical;
    ELSE
        RAISE EXCEPTION 'invalid admin identity payload' USING ERRCODE = '23514';
    END IF;
    bound_route := COALESCE('world/' || (payload#>>'{target,world_id}'), 'global');
    fingerprint := public.admin_identity_digest(payload);
    PERFORM FROM public.admin_effect_authority WHERE singleton FOR SHARE;
    PERFORM public.admin_identity_lock(logical,delivery);
    SELECT * INTO prior FROM public.admin_identity_registry WHERE id=delivery;
    IF EXISTS (SELECT FROM public.admin_identity_registry i
               WHERE i.id=logical AND i.route_key IS NOT NULL AND i.route_key<>bound_route)
        OR prior.id IS NOT NULL AND
        (prior.claimant IS NOT NULL AND (prior.claimant,prior.claimant_epoch)
            IS DISTINCT FROM (NEW.agent_id,NEW.owner_epoch)
         OR prior.route_key IS NOT NULL AND prior.route_key <> bound_route
         OR journal_binding IS NOT NULL AND prior.provenance ? 'binding'
            AND prior.provenance->>'binding' IS DISTINCT FROM journal_binding) THEN
        RAISE EXCEPTION 'admin delivery owner conflict' USING ERRCODE=conflict_code;
    END IF;
    -- 3636 records a distinct, terminal conflicting delivery without changing
    -- the winning command. Reserve that delivery solely for its disposition.
    IF EXISTS (SELECT FROM public.admin_effect_attempts a
               WHERE a.request_id=delivery AND a.operation_id=logical AND a.envelope=payload
                 AND a.state='no_effect' AND a.receipt->>'reason'='ADM_IDEMPOTENCY_CONFLICT') THEN
        IF prior.id IS NULL THEN
            INSERT INTO public.admin_identity_registry
                (id,role,source,operation,operation_version,intent_digest,envelope_fingerprint,state,provenance)
            VALUES (delivery,'disposition','platform',payload->>'operation',
                    (payload->>'operation_version')::int,digest,fingerprint,'reserved',
                    jsonb_build_object('logical_id',logical));
        ELSIF prior.role <> 'disposition' OR prior.envelope_fingerprint IS DISTINCT FROM fingerprint THEN
            RAISE EXCEPTION 'admin disposition conflict' USING ERRCODE=conflict_code;
        END IF;
    ELSIF public.admin_identity_reserve_for('platform',logical,delivery,payload->>'operation',
           (payload->>'operation_version')::int,digest,fingerprint)='conflict' THEN
        RAISE EXCEPTION 'admin delivery identity conflict' USING ERRCODE=conflict_code;
    END IF;
    UPDATE public.admin_identity_registry SET route_key=bound_route WHERE id IN (logical,delivery)
        AND route_key IS NULL;
    UPDATE public.admin_identity_registry SET claimant=NEW.agent_id,claimant_epoch=NEW.owner_epoch,
        provenance=provenance || jsonb_build_object('request',payload)
            || CASE WHEN journal_binding IS NULL THEN '{}'::jsonb
                    ELSE jsonb_build_object('binding',journal_binding) END
        WHERE id=delivery;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_platform_insert() FROM PUBLIC;
CREATE TRIGGER admin_identity_attempt_guard AFTER INSERT ON admin_effect_attempts
    FOR EACH ROW EXECUTE FUNCTION admin_identity_platform_insert();
CREATE TRIGGER admin_identity_journal_guard AFTER INSERT ON admin_result_delivery
    FOR EACH ROW EXECUTE FUNCTION admin_identity_platform_insert();

-- Keep registration's existing conflict return value. The exception block
-- rolls back the newly inserted command too, including delivery-only clashes.
DO $migration$
DECLARE
    body text := pg_get_functiondef('game_admin_register_effect_attempt(jsonb,text,text,bigint)'::regprocedure);
    anchor text := '    INSERT INTO public.admin_effect_commands';
    tail text := '    RETURN CASE WHEN FOUND THEN ''conflict_recorded'' ELSE ''conflict'' END;';
BEGIN
    IF strpos(body,anchor)=0 OR strpos(body,tail)=0 THEN
        RAISE EXCEPTION 'missing active effect registration';
    END IF;
    body := replace(body,anchor,$arm$
    PERFORM public.admin_identity_lock(logical_id,delivery_id);
    BEGIN
    $arm$ || anchor);
    EXECUTE replace(body,tail,tail || $arm$
    EXCEPTION WHEN SQLSTATE 'OI001' THEN RETURN 'conflict';
    END;$arm$);
END $migration$;

CREATE FUNCTION admin_identity_journal_immutable() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF (NEW.request_id,NEW.request,NEW.agent_id,NEW.owner_epoch,NEW.binding)
        IS DISTINCT FROM (OLD.request_id,OLD.request,OLD.agent_id,OLD.owner_epoch,OLD.binding)
       OR (OLD.body->>'request_id'=OLD.request_id::text AND OLD.body->>'admin_operation_id'=OLD.request->>'admin_operation_id' AND NEW.body IS DISTINCT FROM OLD.body) THEN
        RAISE EXCEPTION 'journal identity or result is immutable' USING ERRCODE='42501';
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_journal_immutable() FROM PUBLIC;
CREATE TRIGGER admin_identity_journal_immutable BEFORE UPDATE ON admin_result_delivery
    FOR EACH ROW EXECUTE FUNCTION admin_identity_journal_immutable();

-- Compact receipt writers may claim a pair without a journal. Preserve that
-- occupancy without treating the binding string as a signed request.
CREATE FUNCTION admin_identity_claim_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    operation public.admin_identity_registry;
    delivery public.admin_identity_registry;
    evidence jsonb := jsonb_build_object('binding',NEW.binding,'surface','claim');
BEGIN
    PERFORM public.admin_identity_lock(NEW.operation_id,NEW.request_id);
    SELECT * INTO operation FROM public.admin_identity_registry WHERE id=NEW.operation_id;
    SELECT * INTO delivery FROM public.admin_identity_registry WHERE id=NEW.request_id;
    IF operation.id IS NULL AND delivery.id IS NULL THEN
        INSERT INTO public.admin_identity_registry(id,role,state,provenance)
            VALUES (NEW.operation_id,'logical','occupied_evidence_only',evidence);
        IF NEW.request_id <> NEW.operation_id THEN
            INSERT INTO public.admin_identity_registry(id,role,logical_id,state,provenance)
                VALUES (NEW.request_id,'delivery',NEW.operation_id,'occupied_evidence_only',evidence);
        END IF;
    ELSIF operation.role IS DISTINCT FROM 'logical' OR operation.state IS DISTINCT FROM 'reserved'
       OR delivery.state IS DISTINCT FROM 'reserved'
       OR (NEW.request_id<>NEW.operation_id AND delivery.logical_id IS DISTINCT FROM NEW.operation_id)
       OR (delivery.provenance ? 'binding' AND delivery.provenance->>'binding' IS DISTINCT FROM NEW.binding)
    THEN
        RAISE EXCEPTION 'claim does not match the reserved pair' USING ERRCODE='23505';
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_claim_guard() FROM PUBLIC;
CREATE TRIGGER admin_identity_claim_guard AFTER INSERT ON admin_command_claims
    FOR EACH ROW EXECUTE FUNCTION admin_identity_claim_guard();
