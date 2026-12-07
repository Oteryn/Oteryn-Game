-- Game control appoints database-wide maintenance windows. The migration
-- owner checks the current row, while this receipt keeps the window valid
-- through the same commit as the schema effects.
CREATE TABLE admin_g18_maintenance_windows (
    window_id text PRIMARY KEY CHECK (window_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    database_id text NOT NULL CHECK (database_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    opens_at timestamptz NOT NULL,
    closes_at timestamptz NOT NULL CHECK (closes_at > opens_at)
);

CREATE TABLE admin_g18_migration_window_receipts (
    operation_id uuid PRIMARY KEY,
    window_id text NOT NULL REFERENCES admin_g18_maintenance_windows(window_id),
    closes_at timestamptz NOT NULL
);
CREATE INDEX admin_g18_migration_window_receipts_window
    ON admin_g18_migration_window_receipts(window_id);

CREATE FUNCTION game_admin_g18_migration_window_at_commit() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF clock_timestamp() >= NEW.closes_at THEN
        RAISE EXCEPTION 'ADM-G18 maintenance window expired'
            USING ERRCODE = 'AD001';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER game_admin_g18_migration_window_at_commit
    AFTER INSERT ON admin_g18_migration_window_receipts
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_g18_migration_window_at_commit();

REVOKE ALL ON admin_g18_maintenance_windows, admin_g18_migration_window_receipts FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_g18_migration_window_at_commit() FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON admin_g18_maintenance_windows TO oteryn_game_control;
GRANT SELECT ON admin_g18_migration_window_receipts TO oteryn_game_control;

-- A conflicting logical operation cannot enter the shared attempt table.
-- Journal its signed refusal separately while preserving the original attempt.
CREATE FUNCTION game_admin_g18_migration_conflict(
    p_request jsonb, p_agent text, p_epoch bigint, p_binding text, p_receipt jsonb
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    delivery_id uuid := (p_request->>'request_id')::uuid;
    wanted_operation uuid := (p_request->>'admin_operation_id')::uuid;
    owner public.admin_effect_owners;
    original public.admin_effect_commands;
    retained jsonb;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'db.migrations.apply'
        OR p_request->>'kind' IS DISTINCT FROM 'command'
        OR p_binding IS NULL OR p_binding !~ '^[A-Za-z0-9_-]{43}$' THEN
        RETURN NULL;
    END IF;
    SELECT * INTO owner FROM public.admin_effect_owners WHERE route = 'global' FOR SHARE;
    IF NOT FOUND OR owner.agent_id <> p_agent OR owner.owner_epoch <> p_epoch THEN
        RETURN NULL;
    END IF;
    SELECT * INTO original FROM public.admin_effect_commands c WHERE c.operation_id = wanted_operation FOR SHARE;
    IF NOT FOUND OR (original.route = 'global' AND original.intent_digest = p_binding)
        OR EXISTS (SELECT FROM public.admin_effect_attempts a WHERE a.request_id = delivery_id) THEN
        RETURN NULL;
    END IF;
    IF p_receipt->>'request_id' IS DISTINCT FROM delivery_id::text
        OR p_receipt->>'admin_operation_id' IS DISTINCT FROM wanted_operation::text
        OR p_receipt->>'agent_id' IS DISTINCT FROM p_agent
        OR p_receipt #>> '{error,code}' IS DISTINCT FROM 'ADM_IDEMPOTENCY_CONFLICT'
        OR NOT EXISTS (
            SELECT FROM public.admin_command_ledger l
            WHERE l.ledger_id = (p_receipt->>'game_ledger_id')::uuid
              AND l.request_id = delivery_id AND l.admin_operation_id = wanted_operation
              AND l.agent_id = p_agent AND l.error_code = 'ADM_IDEMPOTENCY_CONFLICT'
        ) THEN
        RETURN NULL;
    END IF;
    INSERT INTO public.admin_result_delivery AS d(agent_id, request_id, request, binding, body)
    VALUES (p_agent, delivery_id, p_request, p_binding, p_receipt)
    ON CONFLICT (agent_id, request_id) DO UPDATE SET body = d.body
    WHERE d.request = p_request AND d.binding = p_binding AND d.body IS NOT NULL
    RETURNING body INTO retained;
    RETURN retained;
END
$$;
REVOKE ALL ON FUNCTION game_admin_g18_migration_conflict(jsonb,text,bigint,text,jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_g18_migration_conflict(jsonb,text,bigint,text,jsonb)
    TO oteryn_game_admin_agent;
