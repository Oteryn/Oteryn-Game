-- GPO-11 private effect for an unissued native raid reservation. The future
-- GPO-0 caller owns staff authorization, signed previews and delivery attempts.
-- The function owner alone may invoke either the plan or the write.

CREATE TABLE game_event_reserved_raid_cancellations (
    issuer TEXT NOT NULL CHECK (octet_length(issuer) BETWEEN 1 AND 128),
    operation_id UUID NOT NULL CHECK (game_node_is_uuid_v7(operation_id)),
    intent_digest BYTEA NOT NULL CHECK (octet_length(intent_digest) = 32),
    firing_id UUID NOT NULL UNIQUE REFERENCES game_world_raid_firings(firing_id),
    approved_plan JSONB NOT NULL CHECK (jsonb_typeof(approved_plan) = 'object'),
    result JSONB NOT NULL CHECK (jsonb_typeof(result) = 'object'),
    PRIMARY KEY (issuer, operation_id)
);
REVOKE ALL ON game_event_reserved_raid_cancellations FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
CREATE TRIGGER game_event_reserved_raid_cancellations_immutable
    BEFORE UPDATE OR DELETE OR TRUNCATE ON game_event_reserved_raid_cancellations
    FOR EACH STATEMENT EXECUTE FUNCTION game_durability_reject_history_mutation();

CREATE VIEW game_raid_withdrawn_reservations AS
SELECT firing_id FROM game_event_reserved_raid_cancellations;
REVOKE ALL ON game_raid_withdrawn_reservations FROM PUBLIC;
GRANT SELECT ON game_raid_withdrawn_reservations TO oteryn_game_runtime;

CREATE FUNCTION game_event_reserved_raid_cancel_plan(p_world UUID, p_firing UUID) RETURNS JSONB
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp
SET lock_timeout = '100ms' AS $$
DECLARE
    firing game_world_raid_firings%ROWTYPE;
    schedule game_world_raid_schedules%ROWTYPE;
    targets JSONB;
BEGIN
    -- The scheduler and runner acquire the admission and reset fences first.
    PERFORM game_world_reset_lock_admission();
    SELECT f.* INTO firing FROM game_world_raid_firings f
     WHERE f.firing_id = p_firing AND f.world_id = p_world;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'EVENT_TRANSITION_INVALID';
    END IF;
    IF firing.reset_epoch = 0 OR NOT game_world_reset_map_epoch_current(p_world, firing.reset_epoch)
        OR NOT EXISTS (
            SELECT 1 FROM game_world_reset_epochs e
             WHERE e.world_id = p_world AND e.reset_epoch = firing.reset_epoch
               AND e.target_digest = firing.bundle_digest
        )
    THEN
        RAISE EXCEPTION 'WORLD_NOT_READY';
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended('oteryn:raid-world:' || encode(uuid_send(p_world), 'hex'), 0)) THEN
        RAISE EXCEPTION 'ADM_BUSY';
    END IF;

    SELECT s.* INTO STRICT schedule FROM game_world_raid_schedules s
     WHERE s.world_id = p_world AND s.raid_key = firing.raid_key FOR UPDATE;
    SELECT f.* INTO STRICT firing FROM game_world_raid_firings f
     WHERE f.firing_id = p_firing AND f.world_id = p_world FOR UPDATE;

    -- Legacy scheduler reservations use this cursor/step owner. Feroxa's
    -- dedicated occurrence owns additional effects even without a raid step.
    IF firing.raid_key = 'raid:edron.feroxa' OR NOT EXISTS (
        SELECT 1 FROM game_world_raid_schedule_sources
         WHERE world_id = p_world AND raid_key = firing.raid_key AND source_kind = 1
    ) THEN
        RAISE EXCEPTION 'EVENT_DEFINITION_UNAPPROVED';
    END IF;
    IF firing.state <> 1 OR schedule.retired OR schedule.reset_epoch <> firing.reset_epoch
        OR schedule.next_firing_ordinal <> firing.ordinal + 1
        OR floor(extract(epoch FROM clock_timestamp()) * 1000) >= firing.fired_at_ms
        OR EXISTS (SELECT 1 FROM game_world_raid_step_receipts WHERE firing_id = p_firing)
        OR EXISTS (
            SELECT 1 FROM game_world_raid_channel_runs
             WHERE firing_id = p_firing AND (committed_steps <> 0 OR state <> 1)
        )
    THEN
        RAISE EXCEPTION 'EVENT_TRANSITION_INVALID';
    END IF;
    IF schedule.revision >= 18446744073709551615 THEN
        RAISE EXCEPTION 'EVENT_SCHEDULE_CONFLICT';
    END IF;

    SELECT jsonb_agg(jsonb_build_object(
        'channel_id', channel_id, 'owner_generation', owner_generation::text
    ) ORDER BY channel_id) INTO targets FROM (
        SELECT t.channel_id, t.owner_generation
          FROM game_world_raid_targets t WHERE t.firing_id = p_firing
         ORDER BY t.channel_id LIMIT 13
    ) AS frozen;
    IF targets IS NULL OR jsonb_array_length(targets) > 12 THEN
        RAISE EXCEPTION 'EVENT_SCHEDULE_CONFLICT';
    END IF;

    -- A native firing reservation is a World decision, even with one target.
    RETURN jsonb_build_object(
        'action', 'CANCEL', 'risk_class', 'R4', 'world_id', p_world,
        'event_instance_id', p_firing, 'event_definition_id', firing.raid_key,
        'definition_revision', encode(firing.bundle_digest, 'hex'),
        'state_revision', schedule.revision::text, 'reset_epoch', firing.reset_epoch::text,
        'schedule_window', jsonb_build_object(
            'starts_at_ms', firing.fired_at_ms::text, 'ends_at_ms', firing.deadline_ms::text
        ),
        'targets', targets, 'old_state', 'SCHEDULED', 'new_state', 'CANCELLED',
        'reward_impact', 'NONE', 'cleanup_impact', 'NONE'
    );
END;
$$;
REVOKE ALL ON FUNCTION game_event_reserved_raid_cancel_plan(UUID, UUID)
    FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;

CREATE FUNCTION game_event_cancel_reserved_raid(
    p_issuer TEXT, p_operation UUID, p_intent_digest BYTEA, p_world UUID, p_firing UUID,
    p_approved_plan JSONB, p_expires_at_ms BIGINT
) RETURNS JSONB
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp
SET lock_timeout = '100ms' AS $$
DECLARE
    retained game_event_reserved_raid_cancellations%ROWTYPE;
    current_plan JSONB;
    decided_at_ms BIGINT;
    decision JSONB;
BEGIN
    IF p_issuer IS NULL OR octet_length(p_issuer) NOT BETWEEN 1 AND 128
        OR NOT game_node_is_uuid_v7(p_operation)
        OR NOT game_node_is_uuid_v7(p_world) OR NOT game_node_is_uuid_v7(p_firing)
        OR octet_length(p_intent_digest) IS DISTINCT FROM 32
        OR jsonb_typeof(p_approved_plan) IS DISTINCT FROM 'object'
        OR p_expires_at_ms IS NULL
    THEN
        RAISE EXCEPTION 'ADM_INVALID_PARAMS';
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended('oteryn:event-cancel:' || p_issuer || ':' || p_operation, 0)) THEN
        RAISE EXCEPTION 'ADM_BUSY';
    END IF;
    SELECT c.* INTO retained FROM game_event_reserved_raid_cancellations c
     WHERE c.issuer = p_issuer AND c.operation_id = p_operation;
    IF FOUND THEN
        IF retained.intent_digest IS DISTINCT FROM p_intent_digest
            OR retained.firing_id IS DISTINCT FROM p_firing
            OR retained.approved_plan IS DISTINCT FROM p_approved_plan
            OR retained.approved_plan->>'world_id' IS DISTINCT FROM p_world::text
        THEN
            RAISE EXCEPTION 'ADM_IDEMPOTENCY_CONFLICT';
        END IF;
        RETURN retained.result;
    END IF;

    IF floor(extract(epoch FROM clock_timestamp()) * 1000) >= p_expires_at_ms THEN
        RAISE EXCEPTION 'ADM_EXPIRED';
    END IF;
    current_plan := game_event_reserved_raid_cancel_plan(p_world, p_firing);
    IF current_plan IS DISTINCT FROM p_approved_plan THEN
        RAISE EXCEPTION 'ADM_PREVIEW_STALE';
    END IF;
    decided_at_ms := floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint;
    IF decided_at_ms >= p_expires_at_ms THEN
        RAISE EXCEPTION 'ADM_EXPIRED';
    END IF;
    IF decided_at_ms >= (current_plan #>> '{schedule_window,starts_at_ms}')::bigint THEN
        RAISE EXCEPTION 'EVENT_TRANSITION_INVALID';
    END IF;

    UPDATE game_world_raid_firings SET state = 3 WHERE firing_id = p_firing;
    UPDATE game_world_raid_schedules SET revision = revision + 1
     WHERE world_id = p_world AND raid_key = current_plan->>'event_definition_id';
    decision := jsonb_build_object(
        'world_id', p_world, 'event_instance_id', p_firing,
        'event_definition_id', current_plan->>'event_definition_id',
        'definition_revision', current_plan->>'definition_revision',
        'old_state', 'SCHEDULED', 'new_state', 'CANCELLED',
        'state_revision', ((current_plan->>'state_revision')::numeric + 1)::text,
        'transitioned_at_ms', decided_at_ms::text
    );
    INSERT INTO game_event_reserved_raid_cancellations
        (issuer, operation_id, intent_digest, firing_id, approved_plan, result)
    VALUES (p_issuer, p_operation, p_intent_digest, p_firing, current_plan, decision);
    RETURN decision;
END;
$$;
REVOKE ALL ON FUNCTION game_event_cancel_reserved_raid(TEXT, UUID, BYTEA, UUID, UUID, JSONB, BIGINT)
    FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
