-- The cut of 3661 ordered the source revisions as text, because the output column of
-- source_revision::text has the same name. At 99 and 100 it read 99, so a later assignment
-- change left the cut the same. The table name makes the order numeric.
CREATE OR REPLACE FUNCTION game_admin_world_retirement_cut(p_world uuid) RETURNS bytea
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT sha256(convert_to('oteryn:world-retirement-cut:v1', 'UTF8')
                  || uuid_send(a.world_id) || uuid_send(a.revision)
                  || convert_to(COALESCE((
                      SELECT s.source_revision::text FROM public.game_runtime_scope_assignments AS s
                      WHERE s.world_id = a.world_id ORDER BY s.source_revision DESC LIMIT 1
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
