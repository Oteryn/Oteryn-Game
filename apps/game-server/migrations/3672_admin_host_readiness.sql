-- Persist the exact enqueue attempt across connection loss and supervisor exit.
ALTER TABLE public.game_node_bootstrap_authorizations ADD COLUMN host_start_attempt uuid;

-- Only the supervisor's definer functions may set an attempt. Retain the
-- control role's INSERT privileges on the original authorization columns.
REVOKE INSERT ON public.game_node_bootstrap_authorizations FROM oteryn_game_control;
GRANT INSERT (authorization_digest, launch_binding, supersedes_node_id, issued_at, consumed_node_id, consumed_at)
    ON public.game_node_bootstrap_authorizations TO oteryn_game_control;

CREATE OR REPLACE FUNCTION public.game_node_bootstrap_authorization_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE'
       AND NEW.authorization_digest = OLD.authorization_digest
       AND NEW.launch_binding = OLD.launch_binding
       AND NEW.supersedes_node_id IS NOT DISTINCT FROM OLD.supersedes_node_id
       AND NEW.issued_at = OLD.issued_at
       AND OLD.consumed_node_id IS NULL THEN
        IF NEW.consumed_node_id IS NOT NULL AND OLD.host_start_attempt IS NOT NULL THEN
            RAISE EXCEPTION 'host start enqueue is unresolved' USING ERRCODE = '55P03';
        END IF;
        IF (NEW.consumed_node_id IS NOT NULL AND NEW.host_start_attempt IS NULL)
           OR (NEW.consumed_node_id IS NULL
               AND (OLD.host_start_attempt IS NULL) <> (NEW.host_start_attempt IS NULL)) THEN
            RETURN NEW;
        END IF;
    END IF;
    RAISE EXCEPTION 'GameNode bootstrap authorization is single-use and immutable' USING ERRCODE = '23514';
END;
$$;

CREATE FUNCTION public.game_node_host_start_revocation_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    v_attempt uuid;
BEGIN
    SELECT host_start_attempt INTO v_attempt
      FROM public.game_node_bootstrap_authorizations
     WHERE authorization_digest = NEW.authorization_digest
       FOR UPDATE;
    IF v_attempt IS NOT NULL THEN
        RAISE EXCEPTION 'host start enqueue is unresolved' USING ERRCODE = '55P03';
    END IF;
    RETURN NEW;
END;
$$;

REVOKE ALL ON FUNCTION public.game_node_host_start_revocation_guard() FROM PUBLIC;
CREATE TRIGGER game_node_host_start_revocation_guard
    BEFORE INSERT ON public.game_node_bootstrap_authorization_revocations
    FOR EACH ROW EXECUTE FUNCTION public.game_node_host_start_revocation_guard();

DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'oteryn_game_host_supervisor') THEN
        BEGIN
            CREATE ROLE oteryn_game_host_supervisor NOLOGIN NOINHERIT;
        EXCEPTION WHEN duplicate_object OR unique_violation THEN
            NULL;
        END;
    END IF;
    IF pg_has_role('oteryn_game_admin_read', 'oteryn_game_host_supervisor', 'MEMBER')
       OR pg_has_role('oteryn_game_host_supervisor', 'oteryn_game_admin_read', 'MEMBER') THEN
        RAISE EXCEPTION 'console read and host supervisor roles must be separate' USING ERRCODE = '42501';
    END IF;
END;
$$;

GRANT USAGE ON SCHEMA admin_read TO oteryn_game_host_supervisor;
-- The database owner provisions one assignment for each dedicated login.
-- Use its catalog identity so dropping and recreating a login does not inherit it.
CREATE TABLE admin_read.host_start_assignments (
    login_role regrole PRIMARY KEY,
    launch_binding text NOT NULL REFERENCES public.game_node_bootstrap_authorizations (launch_binding),
    world_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(world_id)),
    channel_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(channel_id))
);
CREATE INDEX host_start_assignments_launch_binding_idx
    ON admin_read.host_start_assignments (launch_binding);
REVOKE ALL ON admin_read.host_start_assignments FROM PUBLIC;
REVOKE ALL ON admin_read.online_characters FROM oteryn_game_host_supervisor;

-- SESSION_USER remains the authenticated login after SET ROLE and inside
-- SECURITY DEFINER. NULL scope arguments are used only by binding-only mutations.
CREATE FUNCTION admin_read.require_host_start_assignment(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid
) RETURNS void
LANGUAGE plpgsql STABLE
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM admin_read.host_start_assignments AS a
         WHERE a.login_role = (SELECT oid::regrole FROM pg_catalog.pg_roles WHERE rolname = SESSION_USER)
           AND a.launch_binding = p_launch_binding
           AND a.world_id = COALESCE(p_world_id, a.world_id)
           AND a.channel_id = COALESCE(p_channel_id, a.channel_id)
    ) THEN
        RAISE EXCEPTION 'host launch assignment denied' USING ERRCODE = '42501';
    END IF;
END;
$$;
REVOKE ALL ON FUNCTION admin_read.require_host_start_assignment(text, uuid, uuid) FROM PUBLIC;

CREATE FUNCTION admin_read.host_start_impact_count(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid
) RETURNS bigint
LANGUAGE plpgsql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM admin_read.require_host_start_assignment(p_launch_binding, p_world_id, p_channel_id);
    RETURN (
        SELECT count(*) FROM (
            SELECT 1 FROM admin_read.online_characters WHERE world_id = p_world_id LIMIT 10001
        ) AS active
    );
END;
$$;
REVOKE ALL ON FUNCTION admin_read.host_start_impact_count(text, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.host_start_impact_count(text, uuid, uuid) TO oteryn_game_host_supervisor;

-- A host start checks the exact installed one-launch binding and Channel.
-- A ready guard is committed only after the current incarnation attests in
-- game_runtime_attest_readiness; the attestation row itself is transient.
CREATE FUNCTION admin_read.host_start_readiness(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid
) RETURNS TABLE (
    authorization_available boolean, node_id uuid, registration_revision text, ownership_generation text,
    publication_revision text
)
LANGUAGE plpgsql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    -- Preserve the console's independent read grant. The dedicated supervisor
    -- role has no console membership and must match the full assignment.
    IF current_setting('role') <> 'oteryn_game_admin_read'
       AND (pg_has_role(SESSION_USER, 'oteryn_game_host_supervisor', 'MEMBER')
            OR NOT pg_has_role(SESSION_USER, 'oteryn_game_admin_read', 'USAGE')) THEN
        PERFORM admin_read.require_host_start_assignment(p_launch_binding, p_world_id, p_channel_id);
    END IF;
    RETURN QUERY
    SELECT a.consumed_node_id IS NULL AND a.host_start_attempt IS NULL AND NOT EXISTS (
               SELECT 1 FROM public.game_node_bootstrap_authorization_revocations AS r
                WHERE r.authorization_digest = a.authorization_digest
           ), n.node_id, n.registration_revision::text,
           s.ownership_generation::text, g.publication_revision::text
      FROM public.game_node_bootstrap_authorizations AS a
      LEFT JOIN public.game_node_registrations AS n
        ON n.node_id = a.consumed_node_id AND n.authorization_digest = a.authorization_digest
       AND n.launch_binding = a.launch_binding
      LEFT JOIN public.game_runtime_scope_assignments AS s
        ON s.scope_key = '\x01'::bytea || uuid_send(p_world_id) || uuid_send(p_channel_id)
       AND s.world_id = p_world_id AND s.channel_id = p_channel_id
       AND s.state = 1 AND n.state = 1
       AND s.holder_node_id = n.node_id
       AND s.holder_registration_revision = n.registration_revision
      LEFT JOIN public.game_durability_admission_runtime_guards AS g
        ON g.scope_key = s.scope_key
       AND g.ownership_generation = s.ownership_generation AND g.ready
     WHERE a.launch_binding = p_launch_binding;
END;
$$;

REVOKE ALL ON FUNCTION admin_read.host_start_readiness(text, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.host_start_readiness(text, uuid, uuid) TO oteryn_game_admin_read, oteryn_game_host_supervisor;

-- Take the same row lock as registration and revocation. Read revocation
-- in a fresh statement so a revocation committed before the lock is visible.
-- Commit the attempt before sending StartUnit.
CREATE FUNCTION admin_read.lock_host_start_launch(p_launch_binding text, p_attempt uuid)
RETURNS boolean
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    v_digest bytea;
BEGIN
    PERFORM admin_read.require_host_start_assignment(p_launch_binding, NULL, NULL);
    SELECT authorization_digest INTO v_digest
      FROM public.game_node_bootstrap_authorizations
     WHERE launch_binding = p_launch_binding AND consumed_node_id IS NULL AND host_start_attempt IS NULL
       FOR UPDATE NOWAIT;
    IF NOT FOUND OR p_attempt IS NULL OR EXISTS (
        SELECT 1 FROM public.game_node_bootstrap_authorization_revocations
         WHERE authorization_digest = v_digest
    ) THEN
        RETURN false;
    END IF;
    UPDATE public.game_node_bootstrap_authorizations
       SET host_start_attempt = p_attempt
     WHERE authorization_digest = v_digest;
    RETURN true;
END;
$$;

CREATE FUNCTION admin_read.release_host_start_launch(p_launch_binding text, p_attempt uuid)
RETURNS boolean
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM admin_read.require_host_start_assignment(p_launch_binding, NULL, NULL);
    UPDATE public.game_node_bootstrap_authorizations
       SET host_start_attempt = NULL
     WHERE launch_binding = p_launch_binding AND host_start_attempt = p_attempt;
    RETURN FOUND;
END;
$$;

REVOKE ALL ON FUNCTION admin_read.lock_host_start_launch(text, uuid),
    admin_read.release_host_start_launch(text, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.lock_host_start_launch(text, uuid),
    admin_read.release_host_start_launch(text, uuid) TO oteryn_game_host_supervisor;
