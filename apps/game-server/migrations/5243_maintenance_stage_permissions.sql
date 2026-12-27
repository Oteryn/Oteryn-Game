-- GPO-1: a RESTART job needs two grants, `game.world.drain` for its first two stages and
-- `game.world.restart` for the rest. The signed command names the one of the action. Game looks
-- the other one up in the same authority snapshot, for the requester and for the approver.

-- The grant one stage of an action needs, NULL for an unknown pair. Without a stage it is the
-- grant of the action itself. This is MaintenanceAction::stages() of the admin contracts.
CREATE FUNCTION public.game_maintenance_stage_permission(p_action text, p_stage text) RETURNS text
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT permission FROM (VALUES
        ('ENTER_MAINTENANCE', ARRAY['close_admission'], 'game.world.maintenance.set', true),
        ('EXIT_MAINTENANCE', ARRAY['verify_readiness', 'open_admission'], 'game.world.maintenance.set', true),
        ('DRAIN', ARRAY['close_admission', 'drain'], 'game.world.drain', true),
        ('RESTART', ARRAY['close_admission', 'drain'], 'game.world.drain', false),
        ('RESTART', ARRAY['save', 'restart', 'verify_readiness'], 'game.world.restart', true)
    ) AS owned(action, stages, permission, of_action)
    WHERE action = p_action AND CASE WHEN p_stage IS NULL THEN of_action ELSE p_stage = ANY (stages) END
$$;

-- The grant a deferred stage needs. Only the maintenance job signs one per stage, and it has to be
-- the one its action gives the stage. NULL matches no grant.
CREATE FUNCTION public.game_admin_stage_permission(p_envelope jsonb, p_stage jsonb) RETURNS text
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT CASE WHEN p_envelope->>'operation' IS DISTINCT FROM 'world.maintenance.control'
        THEN p_envelope #>> '{actor,permission}'
        ELSE nullif(p_stage #>> '{params,permission}', nullif(p_stage #>> '{params,permission}',
            public.game_maintenance_stage_permission(p_envelope #>> '{params,action}',
                substring(p_stage->>'operation' FROM '^world\.maintenance\.(.*)$'))))
        END
$$;
-- What a stage acts on: its signed targets, and every Channel the admitted maintenance job planned.
-- A stage signs only the World, so without them a grant on a Channel that is gone since the
-- admission would not be missed.
CREATE FUNCTION public.game_admin_stage_targets(p_job_id uuid, p_envelope jsonb, p_stage jsonb)
RETURNS jsonb
LANGUAGE sql STABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT coalesce(p_stage->'targets', '[]') || coalesce((
        SELECT jsonb_agg((p_envelope->'target') || jsonb_build_object(
            'node_id', c.channel->'node_id', 'channel_id', c.channel->'channel_id')
            ORDER BY c.position)
        FROM public.admin_maintenance_jobs j
        CROSS JOIN jsonb_array_elements(j.plan->'channels') WITH ORDINALITY AS c(channel, position)
        WHERE j.operation_id = p_job_id), '[]')
$$;
REVOKE ALL ON FUNCTION public.game_maintenance_stage_permission(text, text),
    public.game_admin_stage_permission(jsonb, jsonb),
    public.game_admin_stage_targets(uuid, jsonb, jsonb) FROM PUBLIC;

DO $migration$
DECLARE
    body text;
    before text;
BEGIN
    body := pg_get_functiondef('public.game_admin_begin_effect_stage(uuid,bigint,text,bigint,text,text)'::regprocedure);
    before := $q$'permission',parent.envelope #>> '{actor,permission}'$q$;
    IF length(body) - length(replace(body, before, '')) <> length(before) THEN
        RAISE EXCEPTION 'expected exactly one stage grant check';
    END IF;
    body := replace(body, before,
        $q$'permission',public.game_admin_stage_permission(parent.envelope,stage.stage)$q$);
    before := $q$jsonb_array_elements(stage.stage->'targets')$q$;
    IF length(body) - length(replace(body, before, '')) <> length(before) THEN
        RAISE EXCEPTION 'expected exactly one stage target list';
    END IF;
    EXECUTE replace(body, before, $q$jsonb_array_elements(
            public.game_admin_stage_targets(job.job_id,parent.envelope,stage.stage))$q$);

    body := pg_get_functiondef('public.game_admit_maintenance_job_v1(jsonb,jsonb,jsonb,text)'::regprocedure);
    before := $q$    -- Multi-permission plans require the shared stage-authorization profile.
    IF EXISTS (
        SELECT 1 FROM jsonb_array_elements(p_plan->'stages') AS stage
        WHERE stage->>'permission' IS DISTINCT FROM p_request #>> '{actor,permission}'
    ) THEN$q$;
    IF length(body) - length(replace(body, before, '')) <> length(before) THEN
        RAISE EXCEPTION 'expected exactly one plan permission check';
    END IF;
    body := replace(body, before,
        $q$    -- The command names the grant of its action, every stage the grant of its kind.
    IF p_request #>> '{actor,permission}' IS DISTINCT FROM
            public.game_maintenance_stage_permission(p_plan->>'action', NULL)
        OR EXISTS (
        SELECT 1 FROM jsonb_array_elements(p_plan->'stages') AS stage
        WHERE stage->>'permission' IS NULL OR stage->>'stage' IS NULL
           OR stage->>'permission' IS DISTINCT FROM
              public.game_maintenance_stage_permission(p_plan->>'action', stage->>'stage')
    ) THEN$q$);
    before := $q$    INSERT INTO public.admin_maintenance_jobs AS job$q$;
    IF length(body) - length(replace(body, before, '')) <> length(before) THEN
        RAISE EXCEPTION 'expected exactly one maintenance job insert';
    END IF;
    EXECUTE replace(body, before,
        $q$    -- The call above holds the authority snapshot and proved the grants of the signed
    -- permission. Both actors also need every other stage grant on every target.
    IF EXISTS (
        SELECT 1 FROM public.admin_effect_authority snapshot
        CROSS JOIN (SELECT DISTINCT stage->>'permission' AS permission
            FROM jsonb_array_elements(p_plan->'stages') AS stage) needed
        CROSS JOIN jsonb_array_elements(v_targets) AS target
        CROSS JOIN (VALUES (p_request #> '{actor,admin_id}'),
            (p_request #> '{approvals,0,admin_id}')) AS held(admin_id)
        WHERE snapshot.singleton AND NOT EXISTS (
            SELECT 1 FROM jsonb_array_elements(snapshot.grants) AS g(value)
            WHERE g.value = jsonb_build_object(
                'admin_id', held.admin_id, 'operation', p_request->'operation',
                'version', p_request->'operation_version',
                'permission', needed.permission, 'target', target))
    ) THEN
        RETURN QUERY SELECT 'ADM_FORBIDDEN'::text, NULL::uuid;
        RETURN;
    END IF;

    INSERT INTO public.admin_maintenance_jobs AS job$q$);
END $migration$;
