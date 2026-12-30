-- The immutable contributor rows for a lever census are the registered
-- characters, including those with zero damage. Keep 3761's ranking, cap,
-- deferred completeness checks, privileges and fixed search path intact.
ALTER TABLE game_boss_reward_deaths
    ADD COLUMN lever_census boolean NOT NULL DEFAULT false;

DO $migration$
DECLARE
    original text := pg_get_functiondef('game_boss_reward_death_complete()'::regprocedure);
    anchor constant text := 'WHERE CASE';
BEGIN
    IF regexp_count(original, anchor) <> 1 THEN
        RAISE EXCEPTION 'unexpected boss eligibility function';
    END IF;
    EXECUTE replace(original, anchor, anchor || ' WHEN NEW.lever_census THEN true');
END
$migration$;
