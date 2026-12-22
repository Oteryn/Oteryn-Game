-- Reason 4 has two producers: the daily Premium job (3935) and a staff disband (4135).
-- 4135 treated every reason-4 start as a staff one, so a Guild whose Premium deficit was
-- overdue could never start its disband. The staff job identity selects the staff proof.
ALTER TABLE game_guild_job_checkpoints
    DROP CONSTRAINT game_guild_job_staff_origin,
    ADD CONSTRAINT game_guild_job_staff_origin CHECK (staff_operation_id IS NULL OR reason=4);

DO $migration$
DECLARE
    definition text;
    anchor text;
BEGIN
    SELECT pg_get_functiondef('game_guild_job_start_allowed()'::regprocedure) INTO STRICT definition;
    anchor := E'\n IF NEW.reason=4 THEN\n';
    IF strpos(definition,anchor)=0 THEN RAISE EXCEPTION 'Guild start guard shape changed'; END IF;
    EXECUTE replace(definition,anchor,E'\n IF NEW.staff_operation_id IS NOT NULL THEN\n');
    SELECT pg_get_functiondef('game_guild_job_proven()'::regprocedure) INTO STRICT definition;
    anchor := E'\n IF j.reason=4 THEN\n';
    IF strpos(definition,anchor)=0 THEN RAISE EXCEPTION 'Guild start proof shape changed'; END IF;
    EXECUTE replace(definition,anchor,E'\n IF j.staff_operation_id IS NOT NULL THEN\n');
END
$migration$;
