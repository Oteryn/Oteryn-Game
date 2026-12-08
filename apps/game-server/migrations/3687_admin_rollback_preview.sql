-- Retain projections for the lifetime of the exact delivery journal entry.
-- Kick stores unsigned node evidence. Sanctions store the signed response.
ALTER TABLE public.admin_result_delivery ADD COLUMN rollback_preview jsonb;

CREATE FUNCTION public.game_admin_retain_kick_preview(
    p_agent text, p_request jsonb, p_binding text, p_revision text, p_preview jsonb
) RETURNS jsonb
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    WITH decision AS MATERIALIZED (SELECT clock_timestamp() AS completed_at)
    UPDATE public.admin_result_delivery AS d
    SET rollback_preview = COALESCE(d.rollback_preview, jsonb_build_object(
        'effective_revision', p_revision,
        'preview', p_preview,
        'completed_at', to_char(decision.completed_at AT TIME ZONE 'UTC',
                                'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
    ))
    FROM decision
    WHERE d.agent_id = p_agent AND d.request_id = (p_request->>'request_id')::uuid
      AND d.request = p_request AND d.binding = p_binding AND d.retry_at <> 'infinity'
      AND p_request->>'kind' = 'command' AND p_request->>'operation' = 'player.kick'
      AND p_request->>'operation_version' = '2' AND p_request->'dry_run' = 'true'::jsonb
      AND decision.completed_at < (p_request->>'expires_at')::timestamptz
    RETURNING d.rollback_preview->'preview'
$$;

REVOKE ALL ON FUNCTION public.game_admin_retain_kick_preview(text,jsonb,text,text,jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_admin_retain_kick_preview(text,jsonb,text,text,jsonb)
    TO oteryn_game_runtime;
