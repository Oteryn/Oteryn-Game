-- Two carried items may break each other and give nothing but progress: the ointment frees the
-- petrified scream near the cursed crystal (Crystal 201189f8 actions_Ointment.lua:3-22). The
-- selected-input guard of 2460 asked every recipe for a reward item. It now also admits a plan
-- without one that writes a storage. Both operands keep all their checks.
DO $quest_recipe$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_recipe_use_complete()'::regprocedure);
    anchor CONSTANT TEXT := $anchor$OR jsonb_typeof(NEW.plan->'give') IS DISTINCT FROM 'object' THEN$anchor$;
    admitted CONSTANT TEXT := $admitted$OR (jsonb_typeof(NEW.plan->'give') IS DISTINCT FROM 'object'
    AND (coalesce(jsonb_typeof(NEW.plan->'give'),'null')<>'null'
      OR jsonb_typeof(NEW.plan->'storage') IS DISTINCT FROM 'array'
      OR NOT jsonb_path_exists(NEW.plan->'storage','$[*] ? (!(@.preserve == true))'))) THEN$admitted$;
BEGIN
    IF strpos(body, admitted) > 0 THEN
        RETURN;
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Selected recipe guard changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, admitted);
END $quest_recipe$;
