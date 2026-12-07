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
    IF pg_has_role('oteryn_game_admin_read', 'oteryn_game_host_supervisor', 'MEMBER') THEN
        RAISE EXCEPTION 'console read role must not be a host supervisor' USING ERRCODE = '42501';
    END IF;
END;
$$;

GRANT USAGE ON SCHEMA admin_read TO oteryn_game_host_supervisor;
GRANT SELECT ON admin_read.online_characters TO oteryn_game_host_supervisor;

-- A host start checks the exact installed one-launch binding and Channel.
-- A ready guard is committed only after the current incarnation attests in
-- game_runtime_attest_readiness; the attestation row itself is transient.
CREATE FUNCTION admin_read.host_start_readiness(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid
) RETURNS TABLE (
    authorization_available boolean, node_id uuid, registration_revision text, ownership_generation text,
    publication_revision text
)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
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
     WHERE a.launch_binding = p_launch_binding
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
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    WITH released AS (
        UPDATE public.game_node_bootstrap_authorizations
           SET host_start_attempt = NULL
         WHERE launch_binding = p_launch_binding AND host_start_attempt = p_attempt
         RETURNING 1
    )
    SELECT EXISTS (SELECT 1 FROM released)
$$;

REVOKE ALL ON FUNCTION admin_read.lock_host_start_launch(text, uuid),
    admin_read.release_host_start_launch(text, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.lock_host_start_launch(text, uuid),
    admin_read.release_host_start_launch(text, uuid) TO oteryn_game_host_supervisor;
