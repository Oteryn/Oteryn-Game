-- An oven kit bought from a hireling (Crystal 201189f8 data-global/npc/hireling.lua:91,
-- 80 gold) is the ordinary item 6371: it was never wrapped and has no purchase origin.
-- Crystal construction_kits.lua gives it exactly one target, the oven 6355. The writer
-- asked every first unwrap for a wrap, purchase or quest origin, so a bought oven kit
-- could never be placed. The kit's own definition is that origin: it now admits exactly
-- this pair, and only while the item has no wrap history at all. The conversion keeps the
-- same item instance, so a kit becomes one oven once; every later unwrap still needs the
-- matching prior wrap. Decoration kits (23398) keep their existing origin checks.
DO $oven_kit_first_placement$
DECLARE
    body TEXT := pg_get_functiondef('game_house_furniture_wrap(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,NUMERIC,UUID,NUMERIC,NUMERIC,SMALLINT,BYTEA,BYTEA,TEXT,INTEGER,TEXT)'::regprocedure);
    anchor CONSTANT TEXT :=
        $anchor$AND game_house_quest_furniture_target(p_item) IS DISTINCT FROM p_after)$anchor$;
    replacement CONSTANT TEXT := $replacement$AND game_house_quest_furniture_target(p_item) IS DISTINCT FROM p_after
    AND (i.definition_production_key='oteryn:item.tibia.i6371' AND p_after='oteryn:item.tibia.i6355'
     AND NOT EXISTS(SELECT 1 FROM game_house_furniture_wrap_evidence history
      WHERE history.item_instance_id=p_item)) IS NOT TRUE)$replacement$;
BEGIN
    IF strpos(body, replacement) > 0 THEN
        RETURN;
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'House furniture first-unwrap provenance check changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, replacement);
END $oven_kit_first_placement$;
