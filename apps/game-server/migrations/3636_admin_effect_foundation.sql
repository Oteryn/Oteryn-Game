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
    permission text NOT NULL,
    targets jsonb NOT NULL,
    checked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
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
    IF expires IS NULL OR clock_timestamp() >= expires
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
        (request_id, operation_id, authority_revision, requester, approver, permission, targets, expires_at)
    VALUES
        ((p_request->>'request_id')::uuid, (p_request->>'admin_operation_id')::uuid,
         snapshot.revision, requester, approver, permission, p_targets, expires);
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
