-- Admit the Collector's nonportable source corpse through the existing Ground proof.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    predecessor TEXT := '''oteryn:item.tibia.i4993'')';
BEGIN
    IF (length(body)-length(replace(body,predecessor,'')))/length(predecessor) <> 1 THEN
        RAISE EXCEPTION 'Collector Ground admission predecessor changed';
    END IF;
    EXECUTE replace(body, predecessor, '''oteryn:item.tibia.i4993'',''oteryn:item.tibia.i9695'')');
END $migration$;
