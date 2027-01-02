-- A decoration kit on a House tile becomes its decoration in the same place.
-- Crystal 201189f8: data-global/scripts/actions/other/kits.lua:1-34.
-- Rollback: a new migration that takes the pairs out again. Placed decorations stay valid.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_action_house_pair(text,text)'::regprocedure);
    anchor CONSTANT TEXT := 'EXISTS(SELECT 1 FROM (VALUES';
BEGIN
    -- 3336 put its own pairs before the 76 balloon pairs of 0884 and kept this text once.
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'House Item transformation pair layout changed';
    END IF;
    EXECUTE replace(body, anchor, $pairs$EXISTS(SELECT 1 FROM (VALUES
 (37562,37547),(37563,37548),(37564,37549),(37565,37550),(37566,37551),(37567,37552),
 (37568,37553),(37569,37554),(37570,37555),(37571,37556),(37717,37557),(39695,39694),$pairs$);
END $migration$;
