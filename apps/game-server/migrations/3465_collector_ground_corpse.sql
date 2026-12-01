-- Admit the Collector's nonportable source corpse through the existing Ground proof.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    anchor CONSTANT TEXT := 'i.definition_production_key IN (';
BEGIN
    IF strpos(body, '''oteryn:item.tibia.i9695''') = 0 THEN
        IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
            RAISE EXCEPTION 'Collector Ground admission predecessor changed';
        END IF;
        EXECUTE replace(body, anchor, anchor || '''oteryn:item.tibia.i9695'',');
    END IF;
END $migration$;
