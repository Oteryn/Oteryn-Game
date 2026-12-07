-- Game-owned staff projection. A scope is complete only from its activation;
-- the trigger projects native committed character enforcement receipts prospectively.
CREATE TABLE incident_evidence_scopes (
    scope_ref uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    case_id uuid NOT NULL,
    world_id uuid NOT NULL,
    character_id uuid NOT NULL,
    evidence_epoch uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),
    covered_from timestamptz NOT NULL DEFAULT clock_timestamp(),
    enabled boolean NOT NULL DEFAULT false,
    policy_revision uuid NOT NULL DEFAULT gen_random_uuid(),
    source_revision bigint NOT NULL DEFAULT 0 CHECK (source_revision >= 0),
    UNIQUE (case_id, world_id, character_id)
);

CREATE TABLE incident_evidence_assignments (
    scope_ref uuid NOT NULL REFERENCES incident_evidence_scopes(scope_ref),
    actor_id text NOT NULL CHECK (length(actor_id) BETWEEN 1 AND 128),
    restricted_allowed boolean NOT NULL DEFAULT false,
    grant_revision uuid NOT NULL DEFAULT gen_random_uuid(),
    PRIMARY KEY (scope_ref, actor_id)
);

CREATE FUNCTION incident_evidence_rotate_policy() RETURNS trigger LANGUAGE plpgsql
SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF TG_TABLE_NAME = 'incident_evidence_assignments' THEN
        NEW.grant_revision := gen_random_uuid();
    ELSIF TG_OP = 'INSERT' THEN
        -- A new scope is invisible until commit. Fence its identity before
        -- creating the row, so projectors can order against it even then.
        PERFORM pg_advisory_xact_lock(hashtextextended(
            format('incident-scope:%s:%s:%s', NEW.case_id, NEW.world_id, NEW.character_id), 0));
        IF NEW.enabled THEN
            NEW.covered_from := clock_timestamp();
        END IF;
    ELSIF NEW.enabled IS DISTINCT FROM OLD.enabled THEN
        NEW.policy_revision := gen_random_uuid();
        IF NEW.enabled THEN
            NEW.evidence_epoch := gen_random_uuid();
            NEW.covered_from := clock_timestamp();
        END IF;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER incident_evidence_assignment_revision BEFORE INSERT OR UPDATE
ON incident_evidence_assignments FOR EACH ROW EXECUTE FUNCTION incident_evidence_rotate_policy();
CREATE TRIGGER incident_evidence_scope_revision BEFORE INSERT OR UPDATE OF enabled
ON incident_evidence_scopes FOR EACH ROW EXECUTE FUNCTION incident_evidence_rotate_policy();

CREATE TABLE incident_evidence_events (
    scope_ref uuid NOT NULL REFERENCES incident_evidence_scopes(scope_ref),
    source_revision bigint NOT NULL CHECK (source_revision > 0),
    evidence_epoch uuid NOT NULL,
    event_id uuid NOT NULL DEFAULT gen_random_uuid() UNIQUE,
    occurred_at timestamptz NOT NULL,
    source_operation_id uuid NOT NULL UNIQUE,
    source_ledger_id uuid NOT NULL UNIQUE,
    source_digest bytea NOT NULL CHECK (octet_length(source_digest) = 32),
    PRIMARY KEY (scope_ref, source_revision)
);
CREATE INDEX incident_evidence_events_scope_window
    ON incident_evidence_events(scope_ref, evidence_epoch, occurred_at, source_revision);
CREATE TRIGGER incident_evidence_events_immutable BEFORE UPDATE OR TRUNCATE
ON incident_evidence_events FOR EACH STATEMENT EXECUTE FUNCTION admin_ledger_append_only();
CREATE INDEX incident_evidence_events_expiry ON incident_evidence_events(occurred_at, event_id);

CREATE FUNCTION incident_evidence_project_enforcement() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_case text;
    v_scope uuid;
    v_enabled boolean;
    v_revision bigint;
    v_epoch uuid;
    v_occurrence timestamptz;
BEGIN
    v_case := (convert_from(NEW.canonical_request, 'UTF8')::jsonb)#>>'{reason,ticket_ref}';
    IF v_case IS NULL OR v_case !~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
        OR NEW.target->>'world_id' IS NULL OR NEW.target->>'character_id' IS NULL
        OR NOT pg_input_is_valid(NEW.target->>'world_id', 'uuid')
        OR NOT pg_input_is_valid(NEW.target->>'character_id', 'uuid') THEN
        RETURN NEW;
    END IF;

    -- Take the creation fence before the row lock. Find the row by identity
    -- before checking enabled, so a concurrent enable cannot hide the row
    -- behind a stale disabled version.
    PERFORM pg_advisory_xact_lock(hashtextextended(
        format('incident-scope:%s:%s:%s', v_case::uuid,
               (NEW.target->>'world_id')::uuid, (NEW.target->>'character_id')::uuid), 0));
    SELECT s.scope_ref, s.enabled INTO v_scope, v_enabled
      FROM public.incident_evidence_scopes s
     WHERE s.case_id = v_case::uuid
       AND s.world_id = (NEW.target->>'world_id')::uuid
       AND s.character_id = (NEW.target->>'character_id')::uuid
     ORDER BY s.scope_ref
     FOR UPDATE;
    IF NOT FOUND OR NOT v_enabled THEN
        RETURN NEW;
    END IF;

    -- Keep the scope lock through the projection and ledger commit.
    UPDATE public.incident_evidence_scopes
       SET source_revision = source_revision + 1
     WHERE scope_ref = v_scope
     RETURNING source_revision, evidence_epoch INTO v_revision, v_epoch;
    v_occurrence := clock_timestamp();
    INSERT INTO public.incident_evidence_events
        (scope_ref, source_revision, evidence_epoch, occurred_at, source_operation_id,
         source_ledger_id, source_digest)
    VALUES (v_scope, v_revision, v_epoch, v_occurrence, NEW.admin_operation_id, NEW.ledger_id,
            sha256(NEW.canonical_request));
    RETURN NEW;
END
$$;

CREATE TRIGGER incident_evidence_enforcement_receipt AFTER INSERT ON admin_command_ledger
FOR EACH ROW WHEN (
    NEW.status = 'succeeded'
    AND NEW.operation IN ('sanction.ban.character', 'sanction.mute', 'sanction.notation.add',
                          'sanction.revoke', 'sanction.unmute')
)
EXECUTE FUNCTION incident_evidence_project_enforcement();

-- The agent may take a shared scope/assignment lock without receiving UPDATE rights.
CREATE FUNCTION incident_evidence_lock_scope(p_scope uuid, p_case uuid, p_world uuid,
    p_character uuid, p_actor text)
RETURNS TABLE (evidence_epoch uuid, source_revision bigint, policy_revision uuid,
    grant_revision uuid, restricted_allowed boolean, covered_from_seconds bigint)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT s.evidence_epoch, s.source_revision, s.policy_revision, a.grant_revision,
           a.restricted_allowed, ceil(extract(epoch FROM s.covered_from))::bigint
    FROM public.incident_evidence_scopes s
    JOIN public.incident_evidence_assignments a USING (scope_ref)
    WHERE s.scope_ref = p_scope AND s.case_id = p_case AND s.world_id = p_world
      AND s.character_id = p_character AND a.actor_id = p_actor AND s.enabled
    FOR SHARE OF s, a
$$;

CREATE TABLE incident_evidence_read_audit (
    audit_id uuid PRIMARY KEY,
    operation_id uuid NOT NULL UNIQUE,
    actor_id text NOT NULL,
    world_id uuid NOT NULL,
    case_id uuid NOT NULL,
    character_id uuid NOT NULL,
    scope_ref uuid NOT NULL,
    window_from timestamptz NOT NULL,
    window_through timestamptz NOT NULL,
    event_families text[] NOT NULL,
    returned_count integer NOT NULL CHECK (returned_count BETWEEN 0 AND 100),
    revealed_field_classes text[] NOT NULL,
    policy_revision uuid NOT NULL,
    cursor_digest text,
    committed_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TRIGGER incident_evidence_read_audit_append_only BEFORE UPDATE OR DELETE OR TRUNCATE
ON incident_evidence_read_audit FOR EACH STATEMENT EXECUTE FUNCTION admin_ledger_append_only();

-- The live reply window retains a receipt without restricted identifiers.
-- Disclosed values exist only in the retained source projection.
CREATE TABLE incident_evidence_page_receipts (
    operation_id uuid PRIMARY KEY REFERENCES incident_evidence_read_audit(operation_id),
    access_revision text NOT NULL,
    expires_at timestamptz NOT NULL,
    response jsonb NOT NULL
);
CREATE INDEX incident_evidence_page_receipts_expiry ON incident_evidence_page_receipts(expires_at, operation_id);

-- The Game database owner runs this in bounded maintenance transactions. Legal
-- holds belong to the source evidence owner and do not extend this projection.
CREATE FUNCTION incident_evidence_purge_expired() RETURNS void
LANGUAGE sql VOLATILE SET search_path = pg_catalog, public, pg_temp AS $$
    DELETE FROM public.incident_evidence_page_receipts WHERE operation_id IN (
        SELECT operation_id FROM public.incident_evidence_page_receipts
        WHERE expires_at <= statement_timestamp()
        ORDER BY expires_at, operation_id LIMIT 1000 FOR UPDATE SKIP LOCKED
    );
    DELETE FROM public.incident_evidence_events WHERE event_id IN (
        SELECT event_id FROM public.incident_evidence_events
        -- Match the read window's elapsed seconds across session time zones.
        WHERE occurred_at < statement_timestamp() - interval '720 hours'
        ORDER BY occurred_at, event_id LIMIT 1000 FOR UPDATE SKIP LOCKED
    );
$$;

REVOKE ALL ON FUNCTION incident_evidence_purge_expired() FROM PUBLIC;
REVOKE ALL ON FUNCTION incident_evidence_rotate_policy(), incident_evidence_project_enforcement(),
    incident_evidence_lock_scope(uuid, uuid, uuid, uuid, text) FROM PUBLIC;
REVOKE ALL ON incident_evidence_scopes, incident_evidence_assignments, incident_evidence_events,
    incident_evidence_read_audit, incident_evidence_page_receipts FROM PUBLIC;
GRANT EXECUTE ON FUNCTION incident_evidence_lock_scope(uuid, uuid, uuid, uuid, text)
    TO oteryn_game_admin_agent;
GRANT SELECT ON incident_evidence_events TO oteryn_game_admin_agent;
GRANT INSERT ON incident_evidence_read_audit TO oteryn_game_admin_agent;
GRANT SELECT ON incident_evidence_read_audit TO oteryn_game_control;
GRANT SELECT, INSERT ON incident_evidence_page_receipts TO oteryn_game_admin_agent;

-- Native ADM character sanction writes evaluate this pure CHECK predicate on
-- their existing enforcement receipt tables. The agent already has INSERT.
GRANT EXECUTE ON FUNCTION game_character_is_uuid_v7(uuid) TO oteryn_game_admin_agent;
