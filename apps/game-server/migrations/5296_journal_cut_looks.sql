-- Lock-free twins of reads that a look makes.
-- First, the two private journal projection reads of 2813. A look
-- runs in one read-only snapshot, where FOR SHARE is refused. It decides no
-- value: every pass that stores a journal row still uses the locking reads.
CREATE FUNCTION game_journal_projection_epoch_observed() RETURNS TEXT
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public AS $$
 SELECT projection_epoch::text FROM public.game_character_account_projection_epoch WHERE epoch_scope=1
$$;
CREATE FUNCTION game_journal_account_projection_observed(p_account UUID) RETURNS TEXT
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public AS $$
 SELECT projection_revision::text FROM public.game_character_account_projections WHERE account_id=p_account
$$;
REVOKE ALL ON FUNCTION game_journal_projection_epoch_observed(),game_journal_account_projection_observed(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_journal_projection_epoch_observed(),game_journal_account_projection_observed(UUID) TO oteryn_game_runtime;
-- The same for the reset period of the Task Board (4106): the kills that an open
-- weekly board counts are read with the caster, in a read-only snapshot. The
-- kill settlement still proves its period with the locking function.
CREATE FUNCTION game_task_board_period_observed(p_world UUID) RETURNS BIGINT
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public AS $$
 SELECT (date_trunc('week', public.game_server_save_day(e.activated_at, e.legacy_six_am)::timestamp)::date
   -DATE '1970-01-01')::bigint
 FROM public.game_world_reset_active a JOIN public.game_world_reset_epochs e USING(world_id,reset_epoch)
 WHERE a.world_id=p_world
$$;
REVOKE ALL ON FUNCTION game_task_board_period_observed(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_task_board_period_observed(UUID) TO oteryn_game_runtime;
