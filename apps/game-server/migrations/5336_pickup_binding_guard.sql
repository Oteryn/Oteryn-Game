-- A pickup merges into a carried stack like a merge does (0159): both stacks need one binding.
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_daily_reward_stack_guard()'::regprocedure);
    old := $old$operation NOT IN(2,3)$old$;
    new := $new$operation NOT IN(2,3,5)$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'daily reward stack guard has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
