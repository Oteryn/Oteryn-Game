-- ADM-01: store the effect receipt and append the ledger within the effect transaction.
CREATE TABLE admin_node_receipts (
    operation_id uuid PRIMARY KEY,
    request_id uuid UNIQUE NOT NULL,
    binding text NOT NULL,
    receipt jsonb NOT NULL CHECK (jsonb_typeof(receipt) = 'object')
);

CREATE TABLE admin_world_admission (
    world_id uuid PRIMARY KEY,
    state text NOT NULL CHECK (state IN ('open', 'closed', 'maintenance')),
    revision uuid NOT NULL
);

REVOKE ALL ON admin_node_receipts, admin_world_admission FROM PUBLIC;
GRANT SELECT, INSERT ON admin_node_receipts TO oteryn_game_runtime;
GRANT SELECT, INSERT, UPDATE ON admin_world_admission TO oteryn_game_runtime;
GRANT SELECT ON admin_node_receipts, admin_world_admission TO oteryn_game_control;
GRANT INSERT ON admin_command_ledger TO oteryn_game_runtime;

-- This gate covers fresh logins and transport replacement on every Channel.
-- Native handoffs have their own authority and can still let a resident leave.
-- The admin writer acquires the session relation lock before changing policy,
-- so an admission in progress either commits before the closure or sees it.
CREATE FUNCTION game_admin_world_admission_gate() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.fresh_replay_key IS NULL THEN
            RETURN NEW;
        END IF;
    ELSIF NEW.current_transport_ref IS NULL
        OR NEW.current_generation = OLD.current_generation
        OR NEW.session_state <> 2 THEN
        RETURN NEW;
    END IF;

    IF EXISTS (
        SELECT 1 FROM public.admin_world_admission
         WHERE world_id = NEW.world_id AND state <> 'open'
    ) THEN
        RAISE EXCEPTION 'World login is closed' USING ERRCODE = 'OTR03';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION game_admin_world_admission_gate() FROM PUBLIC;
CREATE TRIGGER game_admin_world_admission_gate
    BEFORE INSERT OR UPDATE ON game_durability_reconnect_sessions
    FOR EACH ROW EXECUTE FUNCTION game_admin_world_admission_gate();

CREATE VIEW admin_read.world_admission WITH (security_barrier = true) AS
SELECT world_id, state, revision FROM public.admin_world_admission;

-- Runtime Instance fences use the Instance key. The assignment key
-- distinguishes a named House from a native activity Instance.
CREATE FUNCTION game_admin_session_assignment_key(
    world_id uuid, channel_id uuid, house_key text, instance_id uuid
) RETURNS bytea
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, public AS $$
    SELECT CASE
        WHEN channel_id IS NOT NULL THEN '\x01'::bytea || uuid_send(world_id) || uuid_send(channel_id)
        WHEN house_key IS NOT NULL THEN '\x02'::bytea || uuid_send(world_id) || textsend(house_key)
        ELSE '\x03'::bytea || uuid_send(world_id) || uuid_send(instance_id)
    END
$$;
REVOKE ALL ON FUNCTION game_admin_session_assignment_key(uuid, uuid, text, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_session_assignment_key(uuid, uuid, text, uuid)
    TO oteryn_game_runtime, oteryn_game_admin_read;

-- Return only the public selectors for a kick, with no transport references.
CREATE VIEW admin_read.kick_targets WITH (security_barrier = true) AS
SELECT c.character_id, c.world_id, s.game_session_id,
       s.current_generation::text AS session_generation, a.holder_node_id AS node_id
FROM public.game_durability_admission_character_guards c
JOIN public.game_durability_reconnect_sessions s ON s.game_session_id = c.holder_game_session_id
JOIN admin_read.online_characters o ON o.character_id = c.character_id AND o.world_id = c.world_id
JOIN public.game_runtime_scope_assignments a ON a.scope_key = public.game_admin_session_assignment_key(
    s.runtime_scope_world_id, s.runtime_scope_channel_id, s.runtime_scope_house_key, s.runtime_scope_instance_id)
JOIN public.game_durability_admission_runtime_guards g ON g.scope_key =
    CASE WHEN s.runtime_scope_kind = 1 THEN a.scope_key ELSE
         '\x02'::bytea || uuid_send(s.runtime_scope_world_id) || uuid_send(s.runtime_scope_instance_id) END
WHERE a.state = 1 AND g.ready AND NOT s.security_revoked
  AND a.world_id = c.world_id AND s.scope_ownership_generation = a.ownership_generation
  AND g.ownership_generation = a.ownership_generation;

REVOKE ALL ON admin_read.world_admission, admin_read.kick_targets FROM PUBLIC;
GRANT SELECT ON admin_read.world_admission, admin_read.kick_targets TO oteryn_game_admin_read;
