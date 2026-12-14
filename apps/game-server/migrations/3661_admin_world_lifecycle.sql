-- The lifecycle owner stores a Game namespace for a Registry-issued WorldId.
-- Its distinct ChannelIds are retained even when no GameNode owns them.
CREATE TABLE game_admin_world_lifecycle (
    world_id uuid PRIMARY KEY REFERENCES admin_world_admission (world_id)
        CHECK (game_node_is_uuid_v7(world_id)),
    creation_operation_id uuid NOT NULL UNIQUE CHECK (game_node_is_uuid_v7(creation_operation_id)),
    registry_snapshot_digest bytea NOT NULL CHECK (octet_length(registry_snapshot_digest) = 32),
    bundle_digest bytea NOT NULL CHECK (octet_length(bundle_digest) = 32),
    ruleset_revision text NOT NULL CHECK (
        octet_length(ruleset_revision) BETWEEN 1 AND 128
        AND ruleset_revision !~ '[^A-Za-z0-9._:-]'
    ),
    effect_revision bytea NOT NULL CHECK (octet_length(effect_revision) = 32)
);

CREATE TABLE game_admin_world_channels (
    channel_id uuid PRIMARY KEY CHECK (game_node_is_uuid_v7(channel_id)),
    world_id uuid NOT NULL REFERENCES game_admin_world_lifecycle (world_id),
    CHECK (channel_id <> world_id)
);

CREATE INDEX game_admin_world_channels_by_world
    ON game_admin_world_channels (world_id, channel_id);
CREATE INDEX game_admin_world_assignment_census
    ON game_runtime_scope_assignments (world_id, source_revision DESC);
CREATE INDEX game_admin_world_active_assignments
    ON game_runtime_scope_assignments (world_id) WHERE state = 1;

CREATE TABLE game_admin_world_retirements (
    world_id uuid PRIMARY KEY REFERENCES admin_world_admission (world_id)
        CHECK (game_node_is_uuid_v7(world_id)),
    retirement_operation_id uuid NOT NULL UNIQUE CHECK (game_node_is_uuid_v7(retirement_operation_id)),
    retirement_cut bytea NOT NULL CHECK (octet_length(retirement_cut) = 32),
    registry_snapshot_digest bytea NOT NULL CHECK (octet_length(registry_snapshot_digest) = 32),
    archive_digest bytea NOT NULL CHECK (octet_length(archive_digest) = 32),
    effect_revision bytea NOT NULL CHECK (octet_length(effect_revision) = 32)
);

REVOKE ALL ON game_admin_world_lifecycle, game_admin_world_channels, game_admin_world_retirements FROM PUBLIC;
GRANT SELECT ON game_admin_world_lifecycle, game_admin_world_channels, game_admin_world_retirements
    TO oteryn_game_control;

CREATE TRIGGER game_admin_world_lifecycle_immutable
    BEFORE UPDATE OR DELETE ON game_admin_world_lifecycle
    FOR EACH ROW EXECUTE FUNCTION game_durability_reject_history_mutation();
CREATE TRIGGER game_admin_world_channels_immutable
    BEFORE UPDATE OR DELETE ON game_admin_world_channels
    FOR EACH ROW EXECUTE FUNCTION game_durability_reject_history_mutation();

CREATE TRIGGER game_admin_world_retirements_immutable
    BEFORE UPDATE OR DELETE ON game_admin_world_retirements
    FOR EACH ROW EXECUTE FUNCTION game_durability_reject_history_mutation();

CREATE VIEW admin_read.world_lifecycle WITH (security_barrier = true) AS
SELECT a.world_id, w.ruleset_revision, w.bundle_digest,
       COALESCE(r.registry_snapshot_digest, w.registry_snapshot_digest) AS registry_snapshot_digest,
       COALESCE(r.effect_revision, w.effect_revision) AS effect_revision,
       a.state AS admission_state, a.revision AS admission_revision,
       r.archive_digest, r.retirement_operation_id,
       ARRAY(SELECT c.channel_id::text FROM public.game_admin_world_channels AS c
             WHERE c.world_id = a.world_id ORDER BY c.channel_id) AS channel_ids
FROM public.admin_world_admission AS a
LEFT JOIN public.game_admin_world_lifecycle AS w USING (world_id)
LEFT JOIN public.game_admin_world_retirements AS r USING (world_id)
WHERE w.world_id IS NOT NULL OR r.world_id IS NOT NULL;

REVOKE ALL ON admin_read.world_lifecycle FROM PUBLIC;
GRANT SELECT ON admin_read.world_lifecycle TO oteryn_game_admin_read, oteryn_game_admin_agent;

-- Serialize the cut with conflicting World effects and guard relation writers.
-- NOWAIT avoids holding this fence while waiting for those writers.
CREATE FUNCTION game_admin_world_lifecycle_lock(p_world uuid) RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF NOT pg_try_advisory_xact_lock(hashtextextended('admin-world:' || p_world::text, 0)) THEN
        RAISE EXCEPTION 'World lifecycle is busy' USING ERRCODE = '55P03';
    END IF;
    LOCK TABLE public.game_durability_reconnect_sessions,
               public.game_character_roots,
               public.game_runtime_scope_assignments IN SHARE ROW EXCLUSIVE MODE NOWAIT;
END
$$;
REVOKE ALL ON FUNCTION game_admin_world_lifecycle_lock(uuid) FROM PUBLIC;

-- Read-only Game preflight for a validated Registry roster. The effect repeats
-- the same availability test after taking its write fence.
CREATE FUNCTION game_admin_world_create_available(p_world uuid, p_channels uuid[]) RETURNS boolean
LANGUAGE sql STABLE STRICT SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT cardinality(p_channels) BETWEEN 1 AND 100
       AND NOT EXISTS (SELECT FROM public.admin_world_admission WHERE world_id = p_world)
       AND NOT EXISTS (SELECT FROM public.game_character_roots WHERE world_id = p_world)
       AND NOT EXISTS (SELECT FROM public.game_durability_reconnect_sessions
                       WHERE world_id = p_world AND session_state IN (1, 2))
       AND NOT EXISTS (SELECT FROM public.game_runtime_scope_assignments WHERE world_id = p_world)
       AND NOT EXISTS (SELECT FROM public.game_admin_world_channels
                       WHERE channel_id = p_world OR channel_id = ANY(p_channels))
       AND NOT EXISTS (SELECT FROM public.game_admin_world_lifecycle WHERE world_id = ANY(p_channels))
$$;
REVOKE ALL ON FUNCTION game_admin_world_create_available(uuid, uuid[]) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_world_create_available(uuid, uuid[])
    TO oteryn_game_admin_read, oteryn_game_admin_agent;

-- The caller must hold current Registry and effect authorization in this same
-- transaction. This function neither resolves that authority nor commits.
CREATE FUNCTION game_admin_world_create(
    p_world uuid, p_operation uuid, p_registry_digest bytea, p_bundle_digest bytea,
    p_ruleset text, p_channels uuid[]
) RETURNS bytea
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_revision bytea;
BEGIN
    IF p_world IS NULL OR NOT game_node_is_uuid_v7(p_world)
       OR p_operation IS NULL OR NOT game_node_is_uuid_v7(p_operation)
       OR octet_length(p_registry_digest) IS DISTINCT FROM 32
       OR octet_length(p_bundle_digest) IS DISTINCT FROM 32
       OR p_ruleset IS NULL OR octet_length(p_ruleset) NOT BETWEEN 1 AND 128
       OR p_ruleset ~ '[^A-Za-z0-9._:-]'
       OR array_ndims(p_channels) IS DISTINCT FROM 1
       OR cardinality(p_channels) NOT BETWEEN 1 AND 100
       OR EXISTS (
            SELECT FROM unnest(p_channels) AS ch(id)
            WHERE id IS NULL OR NOT game_node_is_uuid_v7(id) OR id = p_world
       )
       OR cardinality(p_channels) <> (SELECT count(DISTINCT id) FROM unnest(p_channels) AS ch(id))
    THEN
        RAISE EXCEPTION 'Invalid world creation binding' USING ERRCODE = '22023';
    END IF;

    PERFORM game_admin_world_lifecycle_lock(p_world);
    IF public.game_admin_world_create_available(p_world, p_channels) IS DISTINCT FROM true
    THEN
        RAISE EXCEPTION 'World identity already has Game state' USING ERRCODE = '23505';
    END IF;

    v_revision := sha256(convert_to('oteryn:world-create:v1', 'UTF8')
                         || uuid_send(p_world) || uuid_send(p_operation));
    INSERT INTO public.admin_world_admission (world_id, state, revision)
        VALUES (p_world, 'closed', p_operation);
    INSERT INTO public.game_admin_world_lifecycle
        (world_id, creation_operation_id, registry_snapshot_digest, bundle_digest,
         ruleset_revision, effect_revision)
        VALUES (p_world, p_operation, p_registry_digest, p_bundle_digest, p_ruleset, v_revision);
    INSERT INTO public.game_admin_world_channels (channel_id, world_id)
        SELECT id, p_world FROM unnest(p_channels) AS ch(id) ORDER BY id;
    RETURN v_revision;
END
$$;

REVOKE ALL ON FUNCTION game_admin_world_create(uuid, uuid, bytea, bytea, text, uuid[]) FROM PUBLIC;

-- A read-only retirement cut exists only after the World was closed and
-- all persisted Channel, House and Instance assignments were revoked.
-- The World-scoped monotone source revision detects intervening assignment
-- changes even if the scopes all return to revoked.
CREATE FUNCTION game_admin_world_retirement_cut(p_world uuid) RETURNS bytea
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT sha256(convert_to('oteryn:world-retirement-cut:v1', 'UTF8')
                  || uuid_send(a.world_id) || uuid_send(a.revision)
                  || convert_to(COALESCE((
                      SELECT source_revision::text FROM public.game_runtime_scope_assignments
                      WHERE world_id = a.world_id ORDER BY source_revision DESC LIMIT 1
                  ), '0'), 'UTF8'))
    FROM public.admin_world_admission AS a
    WHERE a.world_id = p_world AND a.state = 'closed'
      AND NOT EXISTS (SELECT FROM public.game_runtime_scope_assignments
                      WHERE world_id = a.world_id AND state = 1)
      AND NOT EXISTS (SELECT FROM public.game_durability_reconnect_sessions
                      WHERE world_id = a.world_id AND session_state <> 3)
      AND NOT EXISTS (SELECT FROM public.game_admin_world_retirements
                      WHERE world_id = a.world_id)
$$;
REVOKE ALL ON FUNCTION game_admin_world_retirement_cut(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_world_retirement_cut(uuid) TO oteryn_game_admin_read, oteryn_game_admin_agent;

-- Finalize only against the closed cut that the authorized caller archived.
-- A matching cut is a Game precondition, never proof of an external archive.
-- The caller verifies the manifest and commits its GPO-0 receipt with this row.
CREATE FUNCTION game_admin_world_retire(
    p_world uuid, p_operation uuid, p_registry_digest bytea, p_cut bytea, p_archive_digest bytea
) RETURNS bytea
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_revision bytea;
BEGIN
    IF p_world IS NULL OR NOT game_node_is_uuid_v7(p_world)
       OR p_operation IS NULL OR NOT game_node_is_uuid_v7(p_operation)
       OR octet_length(p_registry_digest) IS DISTINCT FROM 32
       OR octet_length(p_cut) IS DISTINCT FROM 32
       OR octet_length(p_archive_digest) IS DISTINCT FROM 32
    THEN
        RAISE EXCEPTION 'Invalid world retirement binding' USING ERRCODE = '22023';
    END IF;

    PERFORM game_admin_world_lifecycle_lock(p_world);
    PERFORM 1 FROM public.admin_world_admission WHERE world_id = p_world FOR UPDATE NOWAIT;
    IF game_admin_world_retirement_cut(p_world) IS DISTINCT FROM p_cut THEN
        RAISE EXCEPTION 'World retirement cut moved or is unavailable' USING ERRCODE = '23514';
    END IF;

    v_revision := sha256(convert_to('oteryn:world-retire:v1', 'UTF8')
                         || uuid_send(p_world) || uuid_send(p_operation) || p_archive_digest);
    -- Change the admission revision so a concurrent or stale snapshot can't
    -- use the pre-retirement admission row as current authority.
    UPDATE public.admin_world_admission SET revision = p_operation WHERE world_id = p_world;
    INSERT INTO public.game_admin_world_retirements
        (world_id, retirement_operation_id, retirement_cut, registry_snapshot_digest,
         archive_digest, effect_revision)
        VALUES (p_world, p_operation, p_cut, p_registry_digest, p_archive_digest, v_revision);
    RETURN v_revision;
END
$$;
REVOKE ALL ON FUNCTION game_admin_world_retire(uuid, uuid, bytea, bytea, bytea) FROM PUBLIC;

CREATE FUNCTION game_admin_world_reject_retired_destination() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    -- Retirement advances this fence row under the same write transaction.
    -- A writer with an obsolete snapshot cannot accept the old row version.
    PERFORM 1 FROM public.admin_world_admission
        WHERE world_id = NEW.world_id FOR SHARE NOWAIT;
    IF EXISTS (SELECT FROM public.game_admin_world_retirements WHERE world_id = NEW.world_id) THEN
        RAISE EXCEPTION 'World is retired' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION game_admin_world_reject_retired_destination() FROM PUBLIC;

CREATE TRIGGER game_admin_world_admission_retired
    BEFORE UPDATE ON admin_world_admission
    FOR EACH ROW EXECUTE FUNCTION game_admin_world_reject_retired_destination();
CREATE TRIGGER game_admin_world_assignment_retired
    BEFORE INSERT OR UPDATE OF state ON game_runtime_scope_assignments
    FOR EACH ROW WHEN (NEW.state = 1)
    EXECUTE FUNCTION game_admin_world_reject_retired_destination();
CREATE TRIGGER game_admin_world_character_insert_retired
    BEFORE INSERT ON game_character_roots
    FOR EACH ROW EXECUTE FUNCTION game_admin_world_reject_retired_destination();
CREATE TRIGGER game_admin_world_character_move_retired
    BEFORE UPDATE OF world_id ON game_character_roots
    FOR EACH ROW WHEN (OLD.world_id <> NEW.world_id)
    EXECUTE FUNCTION game_admin_world_reject_retired_destination();
CREATE TRIGGER game_admin_world_session_insert_retired
    BEFORE INSERT ON game_durability_reconnect_sessions
    FOR EACH ROW WHEN (NEW.session_state IN (1, 2))
    EXECUTE FUNCTION game_admin_world_reject_retired_destination();
CREATE TRIGGER game_admin_world_session_transition_retired
    BEFORE UPDATE OF world_id, session_state ON game_durability_reconnect_sessions
    FOR EACH ROW WHEN (NEW.session_state IN (1, 2) AND
                      (OLD.world_id <> NEW.world_id OR OLD.session_state <> NEW.session_state))
    EXECUTE FUNCTION game_admin_world_reject_retired_destination();

-- Lifecycle writes are valid only with the corresponding approved, successful
-- attempt in this transaction. A prior receipt can't validate a fresh effect.
CREATE FUNCTION game_admin_world_require_receipt() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_operation_id uuid;
    v_result jsonb := jsonb_build_object('world_id', NEW.world_id, 'state', TG_ARGV[1]);
    v_revision text := translate(rtrim(encode(NEW.effect_revision, 'base64'), '='), '+/', '-_');
    v_registry text := translate(rtrim(encode(NEW.registry_snapshot_digest, 'base64'), '='), '+/', '-_');
    v_creation_params jsonb := '{}'::jsonb;
BEGIN
    IF TG_ARGV[0] = 'world.create' THEN
        v_operation_id := NEW.creation_operation_id;
        v_creation_params := jsonb_build_object(
            'bundle_digest', translate(rtrim(encode(NEW.bundle_digest, 'base64'), '='), '+/', '-_'),
            'ruleset_revision', NEW.ruleset_revision
        );
    ELSE
        v_operation_id := NEW.retirement_operation_id;
        v_result := v_result || jsonb_build_object(
            'archive_digest', translate(rtrim(encode(NEW.archive_digest, 'base64'), '='), '+/', '-_')
        );
    END IF;

    IF NOT EXISTS (
        SELECT FROM public.admin_effect_attempts AS attempt
        JOIN public.admin_effect_authorization_audit AS authority USING (request_id, operation_id)
        WHERE attempt.operation_id = v_operation_id
          AND attempt.state = 'committed'
          AND attempt.xmin = pg_current_xact_id()::xid
          AND authority.checked_xact = pg_current_xact_id()
          AND authority.permission = 'game.world.admin'
          AND authority.approval_revision IS NOT NULL
          AND authority.requester = attempt.envelope #>> '{actor,admin_id}'
          AND authority.approver = attempt.envelope #>> '{approvals,0,admin_id}'
          AND authority.approval_id = attempt.envelope #>> '{approvals,0,approval_id}'
          AND authority.targets @> jsonb_build_array(jsonb_build_object('world_id', NEW.world_id))
          AND attempt.envelope #>> '{actor,permission}' = authority.permission
          AND attempt.envelope->>'operation' = TG_ARGV[0]
          AND attempt.envelope->'operation_version' = '1'::jsonb
          AND attempt.envelope->>'risk_class' = 'R4'
          AND attempt.envelope->'dry_run' = 'false'::jsonb
          AND attempt.envelope #>> '{target,world_id}' = NEW.world_id::text
          AND attempt.envelope #>> '{params,registry_snapshot_digest}' = v_registry
          AND attempt.envelope->'params' @> v_creation_params
          AND attempt.receipt->>'status' = 'succeeded'
          AND attempt.receipt->'error' = 'null'::jsonb
          AND attempt.receipt->'dry_run_preview' = 'null'::jsonb
          AND attempt.receipt->>'signature' ~ '^[A-Za-z0-9_-]{86}$'
          AND attempt.receipt->>'effective_revision' = v_revision
          AND attempt.receipt->'result' = v_result
    ) THEN
        RAISE EXCEPTION 'World lifecycle has no matching approved receipt in this transaction'
            USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION game_admin_world_require_receipt() FROM PUBLIC;

CREATE CONSTRAINT TRIGGER game_admin_world_create_receipt
    AFTER INSERT ON game_admin_world_lifecycle DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_world_require_receipt('world.create', 'closed');
CREATE CONSTRAINT TRIGGER game_admin_world_retire_receipt
    AFTER INSERT ON game_admin_world_retirements DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_world_require_receipt('world.retire', 'retired');
