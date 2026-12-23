-- Mango juice keeps the juice squeezer and consumes exactly one mango. Without
-- its own admission the reusable recipe fell into the gathering rule and was
-- refused, so Star-Crossed Lovers II could not continue.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor CONSTANT TEXT := 'ELSIF (NOT NEW.consume_source OR NEW.recipe=''oteryn:gathering.crystal'') AND NEW.recipe NOT IN (''oteryn:skinning.crystal'',''oteryn:fishing.corpse'') THEN';
    replacement CONSTANT TEXT := $craft$
    ELSIF NEW.recipe = 'oteryn:quest-craft/within-the-tides/mango-juice' THEN
        IF NEW.consume_source
            OR NEW.before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i5865'
            OR NEW.before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
            OR NEW.ingredient_item_instance_id IS NULL
            OR NEW.ingredient_count IS DISTINCT FROM 1
            OR NEW.ingredient_consumed_quantity IS DISTINCT FROM 1
            OR NEW.ingredient_before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i5096'
            OR NEW.ingredient_before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
            OR jsonb_array_length(NEW.outputs) IS DISTINCT FROM 1
            OR NEW.outputs->0->>'key' IS DISTINCT FROM 'oteryn:item.tibia.i39338'
            OR NEW.outputs->0->>'revision' IS DISTINCT FROM 'definition-r1'
            OR NEW.outputs->0->>'count' IS DISTINCT FROM '1'
        THEN RAISE EXCEPTION 'mango juice requires one mango and the retained juice squeezer' USING ERRCODE='23514';
        END IF;
    $craft$;
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing retained craft admission';
    END IF;
    EXECUTE replace(body, anchor, replacement || anchor);
END $migration$;
