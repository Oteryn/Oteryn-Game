-- A tool used on the player may leave an item behind (Crystal actions_strange_bucket.lua:71-84:
-- the full strange bucket becomes the empty one), like a tool used on a creature.
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_quest_carried_output_valid(jsonb)'::regprocedure);
    old := $old$COALESCE(plan->>'creature_target','') ~ '^oteryn:creature\.[a-z0-9_]+$'$old$;
    new := '(' || old || $new$ OR jsonb_typeof(plan->'self_target') = 'object')$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'carried quest output proof has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
