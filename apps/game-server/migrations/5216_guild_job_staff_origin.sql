-- Reason 4 is the overdue Premium deficit of GUILDS_V1 section 4. The staff disband start
-- also stores reason 4 and claimed every such row, so the daily Premium job could never
-- start. The authorized staff job reference, not the reason, now identifies a staff start.
ALTER TABLE game_guild_job_checkpoints
    DROP CONSTRAINT game_guild_job_staff_origin,
    ADD CONSTRAINT game_guild_job_staff_origin CHECK (staff_operation_id IS NULL OR reason=4);

DO $migration$
DECLARE
    guard record;
    definition text;
BEGIN
    FOR guard IN SELECT * FROM (VALUES
        ('game_guild_job_start_allowed()', E'\n IF NEW.reason=4 THEN\n', E'\n IF NEW.staff_operation_id IS NOT NULL THEN\n'),
        ('game_guild_job_proven()', E'\n IF j.reason=4 THEN\n', E'\n IF j.staff_operation_id IS NOT NULL THEN\n')
    ) AS guards(signature, anchor, replacement) LOOP
        SELECT pg_get_functiondef(guard.signature::regprocedure) INTO STRICT definition;
        IF strpos(definition, guard.anchor)=0 THEN
            RAISE EXCEPTION 'Guild job guard shape changed for %', guard.signature;
        END IF;
        EXECUTE replace(definition, guard.anchor, guard.replacement);
    END LOOP;
END
$migration$;
