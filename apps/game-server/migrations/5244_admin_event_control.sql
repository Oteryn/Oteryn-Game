-- GPO-11: the operator surface for event instances. The list is a plain read for the admin agent.
-- The two command functions put the shared admin authority in front of the private raid
-- cancellation of migration 3647, whose own functions stay closed to every role.

-- Scheduled and running firings of one World, by instance ID. It takes no lock: `cancellable`
-- repeats the conditions of game_event_reserved_raid_cancel_plan as an observation. The command
-- checks them again under the scheduler and reset fences.
CREATE FUNCTION admin_read.event_instances(p_world uuid, p_after uuid, p_limit integer) RETURNS jsonb
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    WITH observed AS (
        SELECT floor(extract(epoch FROM statement_timestamp()) * 1000)::bigint AS at_ms
    ), found AS (
        SELECT f.*, s.revision, o.at_ms,
               frozen.channels,
               o.at_ms < f.fired_at_ms
                   AND f.raid_key <> 'raid:edron.feroxa'
                   AND NOT s.retired AND s.reset_epoch = f.reset_epoch
                   AND s.next_firing_ordinal = f.ordinal + 1
                   AND s.revision < 18446744073709551615
                   AND f.reset_epoch > 0
                   AND jsonb_array_length(frozen.channels) BETWEEN 1 AND 12
                   AND EXISTS (SELECT 1 FROM public.game_world_raid_schedule_sources
                                WHERE world_id = f.world_id AND raid_key = f.raid_key AND source_kind = 1)
                   AND EXISTS (SELECT 1 FROM public.game_world_reset_active a
                                JOIN public.game_world_reset_epochs e USING (world_id, reset_epoch)
                                WHERE a.world_id = f.world_id AND a.reset_epoch = f.reset_epoch
                                  AND e.target_digest = f.bundle_digest)
                   AND NOT EXISTS (SELECT 1 FROM public.game_world_reset_jobs
                                    WHERE world_id = f.world_id AND phase = 'RETIRING')
                   AND NOT EXISTS (SELECT 1 FROM public.game_world_raid_step_receipts
                                    WHERE firing_id = f.firing_id)
                   AND NOT EXISTS (SELECT 1 FROM public.game_world_raid_channel_runs
                                    WHERE firing_id = f.firing_id AND (committed_steps <> 0 OR state <> 1))
                   AS cancellable
          FROM observed o
          JOIN public.game_world_raid_firings f ON f.world_id = p_world AND f.state = 1
               AND o.at_ms < f.deadline_ms AND (p_after IS NULL OR f.firing_id > p_after)
          JOIN public.game_world_raid_schedules s ON s.world_id = f.world_id AND s.raid_key = f.raid_key
          CROSS JOIN LATERAL (
              SELECT coalesce(jsonb_agg(t.channel_id ORDER BY t.channel_id), '[]'::jsonb) AS channels
                FROM public.game_world_raid_targets t WHERE t.firing_id = f.firing_id
          ) frozen
         ORDER BY f.firing_id
         LIMIT least(greatest(p_limit, 1), 100) + 1
    ), page AS (
        SELECT * FROM found ORDER BY firing_id LIMIT least(greatest(p_limit, 1), 100)
    )
    SELECT jsonb_build_object(
        'world_id', p_world,
        'observed_at_ms', (SELECT at_ms::text FROM observed),
        'instances', coalesce((SELECT jsonb_agg(jsonb_build_object(
            'event_instance_id', firing_id, 'event_definition_id', raid_key,
            'definition_revision', encode(bundle_digest, 'hex'),
            'state', CASE WHEN at_ms < fired_at_ms THEN 'SCHEDULED' ELSE 'RUNNING' END,
            'schedule_window', jsonb_build_object(
                'starts_at_ms', fired_at_ms::text, 'ends_at_ms', deadline_ms::text),
            'state_revision', revision::text, 'reset_epoch', reset_epoch::text,
            'channel_ids', channels, 'cancellable', cancellable
        ) ORDER BY firing_id) FROM page), '[]'::jsonb),
        'next_cursor', CASE WHEN (SELECT count(*) FROM found) > (SELECT count(*) FROM page)
            THEN (SELECT firing_id FROM page ORDER BY firing_id DESC LIMIT 1) END
    )
$$;
REVOKE ALL ON FUNCTION admin_read.event_instances(uuid, uuid, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.event_instances(uuid, uuid, integer) TO oteryn_game_admin_read;

-- A cancellation covers the World, so both actors need a grant on it and on every frozen Channel.
CREATE FUNCTION public.game_event_control_targets(p_target jsonb, p_plan jsonb) RETURNS jsonb
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT jsonb_build_array(p_target) || jsonb_agg(
        p_target || jsonb_build_object('channel_id', frozen.value->'channel_id') ORDER BY frozen.ordinality)
      FROM jsonb_array_elements(p_plan->'targets') WITH ORDINALITY AS frozen
$$;

-- The refusal of a database owner function, or NULL for a fault that is not a refusal.
CREATE FUNCTION public.game_event_control_refusal(p_state text, p_message text) RETURNS jsonb
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT jsonb_build_object('outcome', 'not_issued', 'code', code) FROM (
        SELECT CASE
            WHEN p_state = '55P03' THEN 'ADM_BUSY'
            WHEN p_state = 'P0001' AND p_message IN (
                'ADM_BUSY', 'ADM_EXPIRED', 'ADM_IDEMPOTENCY_CONFLICT', 'ADM_INVALID_PARAMS',
                'ADM_PREVIEW_STALE', 'EVENT_DEFINITION_UNAPPROVED', 'EVENT_SCHEDULE_CONFLICT',
                'EVENT_TRANSITION_INVALID', 'WORLD_NOT_READY') THEN p_message
        END AS code
    ) refusal WHERE code IS NOT NULL
$$;

-- Resolve a signed CANCEL to the current plan and its authorization targets. The locks of the
-- plan stay for the rest of the transaction. Nothing is written.
CREATE FUNCTION public.game_event_control_plan_v1(p_request jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    params jsonb := p_request->'params';
    plan jsonb;
    refusal jsonb;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'world.event.control'
        OR p_request->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR p_request->>'risk_class' IS DISTINCT FROM 'R4'
        OR params->>'action' IS DISTINCT FROM 'CANCEL'
        OR params->>'channel_id' IS NOT NULL THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_INVALID_PARAMS');
    END IF;
    BEGIN
        plan := game_event_reserved_raid_cancel_plan(
            (p_request #>> '{target,world_id}')::uuid, (params->>'event_instance_id')::uuid);
    EXCEPTION WHEN raise_exception OR lock_not_available THEN
        refusal := game_event_control_refusal(SQLSTATE, SQLERRM);
        IF refusal IS NULL THEN RAISE; END IF;
        RETURN refusal;
    END;
    -- The operator chose from a list. A preview of anything else conflicts with the schedule, and
    -- an execution of it no longer matches what was approved.
    IF jsonb_build_array(params->'event_definition_id', params->'definition_revision',
                         params->'expected_state_revision', params->'schedule_window')
        IS DISTINCT FROM jsonb_build_array(plan->'event_definition_id', plan->'definition_revision',
                                           plan->'state_revision', plan->'schedule_window') THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code',
            CASE WHEN p_request->'dry_run' = 'true'::jsonb THEN 'EVENT_SCHEDULE_CONFLICT'
                 ELSE 'ADM_PREVIEW_STALE' END);
    END IF;
    RETURN jsonb_build_object('outcome', 'plan', 'plan', plan,
        'targets', game_event_control_targets(p_request->'target', plan));
END;
$$;

-- Commit an approved CANCEL. The plan is the stored preview the approver saw. The owner compares it
-- with the current one after both grants are proven in this transaction.
CREATE FUNCTION public.game_event_control_cancel_v1(p_request jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    resolved jsonb;
    approved jsonb;
    authority text;
    command record;
    refusal jsonb;
    decision jsonb;
BEGIN
    IF p_request->'dry_run' IS DISTINCT FROM 'false'::jsonb THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_INVALID_PARAMS');
    END IF;
    resolved := game_event_control_plan_v1(p_request);
    IF resolved->>'outcome' <> 'plan' THEN RETURN resolved; END IF;

    SELECT preview.preview #> '{impact,plan}' INTO approved FROM admin_effect_previews preview
     WHERE preview.preview_digest = p_request #>> '{params,preview_digest}'
       AND preview.preview->>'operation' = 'world.event.control'
       AND preview.valid_until > clock_timestamp();
    IF approved IS NULL OR approved IS DISTINCT FROM resolved->'plan' THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_PREVIEW_STALE');
    END IF;

    authority := game_admin_authorize_effect(p_request, resolved->'targets', true);
    IF authority <> 'authorized' THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code',
            CASE authority WHEN 'expired' THEN 'ADM_EXPIRED' ELSE 'ADM_FORBIDDEN' END);
    END IF;

    -- The attempt registered in the ledger names the issuer and binds the signed intent.
    SELECT issuer, intent_digest INTO command FROM admin_effect_commands
     WHERE operation_id = (p_request->>'admin_operation_id')::uuid;
    IF NOT FOUND THEN
        RETURN jsonb_build_object('outcome', 'not_issued', 'code', 'ADM_FORBIDDEN');
    END IF;
    BEGIN
        decision := game_event_cancel_reserved_raid(
            command.issuer, (p_request->>'admin_operation_id')::uuid,
            decode(translate(command.intent_digest, '-_', '+/') || '=', 'base64'),
            (p_request #>> '{target,world_id}')::uuid, (p_request #>> '{params,event_instance_id}')::uuid,
            approved, floor(extract(epoch FROM (p_request->>'expires_at')::timestamptz) * 1000)::bigint);
    EXCEPTION WHEN raise_exception OR lock_not_available THEN
        refusal := game_event_control_refusal(SQLSTATE, SQLERRM);
        IF refusal IS NULL THEN RAISE; END IF;
        RETURN refusal;
    END;
    RETURN jsonb_build_object('outcome', 'cancelled', 'decision', decision);
END;
$$;

REVOKE ALL ON FUNCTION public.game_event_control_targets(jsonb, jsonb),
    public.game_event_control_refusal(text, text),
    public.game_event_control_plan_v1(jsonb),
    public.game_event_control_cancel_v1(jsonb) FROM PUBLIC;
-- Without a published authority snapshot and an agent policy rule nobody can use these.
GRANT EXECUTE ON FUNCTION public.game_event_control_plan_v1(jsonb),
    public.game_event_control_cancel_v1(jsonb) TO oteryn_game_runtime;
