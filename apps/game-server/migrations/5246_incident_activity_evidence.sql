-- GPO-10 activity families: session and sanction transitions of one Character for an assigned
-- case. Every event is written in the transaction of its owner, and only for an enabled case
-- scope that also has a row in `incident_activity_scopes`. Without one nothing is written.
--
-- A failed capture never refuses a login, a logout or a sanction. It leaves a row in
-- `incident_activity_gaps`, and a read of a window over that gap is refused as incomplete.
--
-- The receipt timeline of 3646 is untouched: it keeps its own events and its own revisions.
--
-- Retention is a value of the scope with no default, because the owner has not decided it. The
-- read enforces it. Nothing here deletes events.
CREATE TABLE incident_activity_scopes (
    scope_ref uuid PRIMARY KEY REFERENCES incident_evidence_scopes(scope_ref),
    families text[] NOT NULL CHECK (cardinality(families) > 0 AND array_position(families, NULL) IS NULL
        AND families <@ ARRAY['session_transition', 'sanction_transition']),
    retention_hours integer NOT NULL CHECK (retention_hours BETWEEN 1 AND 87600),
    covered_from timestamptz NOT NULL DEFAULT clock_timestamp(),
    policy_revision uuid NOT NULL DEFAULT gen_random_uuid()
);
-- The only trigger lookup of a gameplay transaction.
CREATE INDEX incident_evidence_scopes_enabled_character
    ON incident_evidence_scopes(character_id, world_id) WHERE enabled;

-- Apart from the scope, so a page that holds the scope does not stop a login.
CREATE TABLE incident_activity_heads (
    scope_ref uuid PRIMARY KEY REFERENCES incident_activity_scopes(scope_ref),
    source_revision bigint NOT NULL CHECK (source_revision > 0)
);

CREATE TABLE incident_activity_events (
    scope_ref uuid NOT NULL REFERENCES incident_activity_scopes(scope_ref),
    source_revision bigint NOT NULL CHECK (source_revision > 0),
    source_authority text NOT NULL CHECK (source_authority IN ('game-session', 'game-enforcement', 'game-staff')),
    evidence_epoch uuid NOT NULL,
    event_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    family text NOT NULL,
    kind text NOT NULL,
    session_generation numeric(20,0),
    sanction_kind text,
    source_event_ref uuid NOT NULL,
    source_digest bytea NOT NULL CHECK (octet_length(source_digest) = 32),
    PRIMARY KEY (scope_ref, source_revision),
    UNIQUE (source_authority, evidence_epoch, event_id),
    CHECK (CASE family
        WHEN 'session_transition' THEN kind IN ('STARTED', 'ENDED')
            AND (session_generation IS NOT NULL) = (kind = 'STARTED') AND sanction_kind IS NULL
        WHEN 'sanction_transition' THEN kind IN ('APPLIED', 'REVOKED', 'EXPIRED')
            AND session_generation IS NULL AND sanction_kind IS NOT NULL
        ELSE false END)
);
CREATE TRIGGER incident_activity_events_immutable BEFORE UPDATE OR TRUNCATE
ON incident_activity_events FOR EACH STATEMENT EXECUTE FUNCTION admin_ledger_append_only();

-- The time in which a fact of the scope was lost. Apart from the scope and insert-only, so a page
-- that holds the scope does not stop the record of a gap.
CREATE TABLE incident_activity_gaps (
    gap_id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    scope_ref uuid NOT NULL REFERENCES incident_activity_scopes(scope_ref),
    family text NOT NULL,
    lost_from timestamptz NOT NULL,
    lost_through timestamptz NOT NULL CHECK (lost_through >= lost_from),
    reason text NOT NULL CHECK (reason ~ '^[0-9A-Z]{5}$')
);
CREATE INDEX incident_activity_gaps_scope ON incident_activity_gaps(scope_ref, lost_from);
CREATE TRIGGER incident_activity_gaps_immutable BEFORE UPDATE OR TRUNCATE
ON incident_activity_gaps FOR EACH STATEMENT EXECUTE FUNCTION admin_ledger_append_only();

-- An added family is covered from now on, so the coverage of the scope starts again.
CREATE FUNCTION incident_activity_rotate_policy() RETURNS trigger LANGUAGE plpgsql
SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    NEW.policy_revision := gen_random_uuid();
    IF TG_OP = 'INSERT' THEN
        NEW.covered_from := clock_timestamp();
    ELSIF NEW.families <@ OLD.families THEN
        NEW.covered_from := OLD.covered_from;
    ELSE
        NEW.covered_from := clock_timestamp();
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER incident_activity_scope_revision BEFORE INSERT OR UPDATE
ON incident_activity_scopes FOR EACH ROW EXECUTE FUNCTION incident_activity_rotate_policy();

-- `p_key` names one transition of one owner row. The same key with the same facts is a repeat.
-- With other facts it is an error, because one of the two would be false evidence.
CREATE FUNCTION incident_activity_record(p_character uuid, p_world uuid, p_authority text, p_key text,
    p_family text, p_kind text, p_generation numeric, p_sanction_kind text, p_ref uuid) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v record;
    v_hash bytea;
    v_event uuid;
    v_digest bytea := sha256(convert_to(jsonb_build_array(p_authority, p_key, p_family, p_kind,
        p_generation::text, p_sanction_kind, p_ref)::text, 'UTF8'));
    v_prior bytea;
    v_revision bigint;
BEGIN
    FOR v IN SELECT s.scope_ref, s.evidence_epoch
        FROM public.incident_evidence_scopes s JOIN public.incident_activity_scopes a USING (scope_ref)
        WHERE s.character_id = p_character AND s.world_id = p_world AND s.enabled
          AND p_family = ANY (a.families)
        ORDER BY s.scope_ref
    LOOP
        -- A UUIDv8 of the epoch and the key: two cases never share an event ID.
        v_hash := substring(sha256(convert_to(
            jsonb_build_array(v.evidence_epoch, p_authority, p_key)::text, 'UTF8')) FROM 1 FOR 16);
        v_hash := set_byte(v_hash, 6, get_byte(v_hash, 6) & 15 | 128);
        v_hash := set_byte(v_hash, 8, get_byte(v_hash, 8) & 63 | 128);
        v_event := encode(v_hash, 'hex')::uuid;
        SELECT source_digest INTO v_prior FROM public.incident_activity_events
         WHERE source_authority = p_authority AND evidence_epoch = v.evidence_epoch AND event_id = v_event;
        IF FOUND THEN
            IF v_prior <> v_digest THEN
                RAISE EXCEPTION 'incident activity source changed' USING ERRCODE = '23514';
            END IF;
            CONTINUE;
        END IF;
        INSERT INTO public.incident_activity_heads AS h(scope_ref, source_revision) VALUES (v.scope_ref, 1)
        ON CONFLICT (scope_ref) DO UPDATE SET source_revision = h.source_revision + 1
        RETURNING h.source_revision INTO v_revision;
        INSERT INTO public.incident_activity_events(scope_ref, source_revision, source_authority,
            evidence_epoch, event_id, occurred_at, family, kind, session_generation, sanction_kind,
            source_event_ref, source_digest)
        VALUES (v.scope_ref, v_revision, p_authority, v.evidence_epoch, v_event, clock_timestamp(),
            p_family, p_kind, p_generation, p_sanction_kind, p_ref, v_digest);
    END LOOP;
END
$$;

CREATE FUNCTION incident_activity_gap(p_character uuid, p_world uuid, p_family text,
    p_from timestamptz, p_state text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    RAISE WARNING 'incident activity % capture failed with SQLSTATE %', p_family, p_state;
    INSERT INTO public.incident_activity_gaps(scope_ref, family, lost_from, lost_through, reason)
    SELECT s.scope_ref, p_family, p_from, clock_timestamp(), p_state
    FROM public.incident_evidence_scopes s JOIN public.incident_activity_scopes a USING (scope_ref)
    WHERE s.character_id = p_character AND s.world_id = p_world AND s.enabled
      AND p_family = ANY (a.families);
EXCEPTION WHEN query_canceled OR OTHERS THEN
    RAISE WARNING 'incident activity % gap was not recorded: SQLSTATE %', p_family, SQLSTATE;
END
$$;

-- One stay spans every session of its admission: an activity, a house or their return opens a
-- new session under the same fresh admission. Deferred, so the successor is visible.
CREATE FUNCTION incident_activity_session() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp SET lock_timeout = '100ms' AS $$
DECLARE v_from timestamptz := clock_timestamp();
BEGIN
    IF TG_OP = 'INSERT' THEN
        PERFORM public.incident_activity_record(NEW.character_id, NEW.world_id, 'game-session',
            'started:' || NEW.game_session_id, 'session_transition', 'STARTED',
            NEW.current_generation, NULL, NEW.game_session_id);
    ELSIF NOT EXISTS (
        SELECT FROM public.game_durability_reconnect_sessions s
        WHERE s.character_id = NEW.character_id AND s.session_state IN (1, 2)
          AND coalesce(s.fresh_replay_key, s.initial_fresh_replay_key)
            = coalesce(NEW.fresh_replay_key, NEW.initial_fresh_replay_key)
    ) THEN
        PERFORM public.incident_activity_record(NEW.character_id, NEW.world_id, 'game-session',
            'ended:' || NEW.game_session_id, 'session_transition', 'ENDED',
            NULL, NULL, NEW.game_session_id);
    END IF;
    RETURN NULL;
EXCEPTION WHEN query_canceled OR OTHERS THEN
    PERFORM public.incident_activity_gap(NEW.character_id, NEW.world_id, 'session_transition',
        v_from, SQLSTATE);
    RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER incident_activity_session_started AFTER INSERT ON game_durability_reconnect_sessions
DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.fresh_replay_key IS NOT NULL)
EXECUTE FUNCTION incident_activity_session();
CREATE CONSTRAINT TRIGGER incident_activity_session_ended AFTER UPDATE ON game_durability_reconnect_sessions
DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (OLD.session_state <> 3 AND NEW.session_state = 3)
EXECUTE FUNCTION incident_activity_session();

-- Platform decisions, native staff mutes and warnings, and staff bans all end in this table.
-- An account-wide decision names no Character and is not in the scope of a Character case.
CREATE FUNCTION incident_activity_enforcement() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp SET lock_timeout = '100ms' AS $$
DECLARE v_from timestamptz := clock_timestamp(); v_world uuid;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF (NEW.state, NEW.decision_revision) IS NOT DISTINCT FROM (OLD.state, OLD.decision_revision) THEN
            RETURN NULL;
        END IF;
    END IF;
    SELECT world_id INTO v_world FROM public.game_character_roots WHERE character_id = NEW.character_id;
    PERFORM public.incident_activity_record(NEW.character_id, v_world, 'game-enforcement',
        concat_ws(':', NEW.sanction_stream_id, NEW.decision_revision, NEW.state), 'sanction_transition',
        CASE NEW.state WHEN 'ACTIVE' THEN 'APPLIED' ELSE NEW.state END,
        NULL, lower(NEW.profile), NEW.sanction_stream_id);
    RETURN NULL;
EXCEPTION WHEN query_canceled OR OTHERS THEN
    PERFORM public.incident_activity_gap(NEW.character_id, v_world, 'sanction_transition',
        v_from, SQLSTATE);
    RETURN NULL;
END
$$;
CREATE TRIGGER incident_activity_enforcement AFTER INSERT OR UPDATE ON game_platform_enforcement_streams
FOR EACH ROW WHEN (NEW.character_id IS NOT NULL AND NEW.state <> 'PENDING')
EXECUTE FUNCTION incident_activity_enforcement();

CREATE FUNCTION incident_activity_staff_disconnect() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp SET lock_timeout = '100ms' AS $$
DECLARE v_from timestamptz := clock_timestamp(); v_character uuid; v_world uuid;
BEGIN
    SELECT character_id, world_id INTO v_character, v_world
    FROM public.game_durability_reconnect_sessions WHERE game_session_id = NEW.game_session_id;
    PERFORM public.incident_activity_record(v_character, v_world, 'game-staff',
        concat_ws(':', NEW.environment, NEW.operation_id, NEW.game_session_id), 'sanction_transition',
        'APPLIED', NULL, 'staff_disconnect', NEW.operation_id);
    RETURN NULL;
EXCEPTION WHEN query_canceled OR OTHERS THEN
    PERFORM public.incident_activity_gap(v_character, v_world, 'sanction_transition', v_from, SQLSTATE);
    RETURN NULL;
END
$$;
CREATE TRIGGER incident_activity_staff_disconnect AFTER INSERT ON game_staff_disconnects
FOR EACH ROW EXECUTE FUNCTION incident_activity_staff_disconnect();

-- Called after `incident_evidence_lock_scope`, which proves the assignment and holds the epoch.
-- The head is read in one statement: every event up to it is committed.
-- `gap` says that a fact of a requested family was lost in the half-open window.
CREATE FUNCTION incident_activity_lock_policy(p_scope uuid, p_families text[], p_from bigint, p_through bigint)
RETURNS TABLE (families text[], source_revision bigint, policy_revision uuid,
    covered_from_seconds bigint, retention_seconds bigint, gap boolean)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT a.families, coalesce(h.source_revision, 0), a.policy_revision,
           ceil(extract(epoch FROM greatest(a.covered_from, s.covered_from)))::bigint,
           a.retention_hours * 3600::bigint,
           EXISTS (SELECT FROM public.incident_activity_gaps g
               WHERE g.scope_ref = p_scope AND g.family = ANY (p_families)
                 AND g.lost_through >= to_timestamp(p_from::double precision)
                 AND g.lost_from < to_timestamp(p_through::double precision))
    FROM public.incident_activity_scopes a
    JOIN public.incident_evidence_scopes s USING (scope_ref)
    LEFT JOIN public.incident_activity_heads h USING (scope_ref)
    WHERE a.scope_ref = p_scope AND s.enabled
    FOR SHARE OF a
$$;

REVOKE ALL ON FUNCTION incident_activity_rotate_policy(), incident_activity_session(),
    incident_activity_enforcement(), incident_activity_staff_disconnect(),
    incident_activity_record(uuid, uuid, text, text, text, text, numeric, text, uuid),
    incident_activity_gap(uuid, uuid, text, timestamptz, text),
    incident_activity_lock_policy(uuid, text[], bigint, bigint) FROM PUBLIC;
REVOKE ALL ON incident_activity_scopes, incident_activity_heads, incident_activity_events,
    incident_activity_gaps FROM PUBLIC;
GRANT EXECUTE ON FUNCTION incident_activity_lock_policy(uuid, text[], bigint, bigint) TO oteryn_game_admin_agent;
GRANT SELECT ON incident_activity_events TO oteryn_game_admin_agent;
