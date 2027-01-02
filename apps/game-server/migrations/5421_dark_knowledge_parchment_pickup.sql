-- 5375 proves the original Dark Knowledge drop. The native parchment is also
-- movable and pickupable, so admit it through the existing portable-body path.
-- Keep the exact mint, ground custody, quantity and destination checks intact.
DO $parchment$
DECLARE
    body TEXT := pg_get_functiondef('game_ordinary_corpse_portable_key(text)'::regprocedure);
    anchor CONSTANT TEXT := '33793,33891,50311';
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1
        OR game_ordinary_corpse_portable_key('oteryn:item.tibia.i28488') THEN
        RAISE EXCEPTION 'Unexpected portable corpse registry predecessor';
    END IF;
    EXECUTE replace(body,anchor,'28488,' || anchor);
END $parchment$;
