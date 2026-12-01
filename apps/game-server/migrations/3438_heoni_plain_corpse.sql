-- Staging already provides Heoni's terminal 500-second corpse chain.
-- Admit the exact nonportable corpse through the existing Ground proof.
DO $heoni$
DECLARE
    body TEXT := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    anchor CONSTANT TEXT := 'i.definition_production_key IN (';
BEGIN
    IF game_summer_corpse_chain('oteryn:item.tibia.i11590') IS DISTINCT FROM ARRAY[11590]
        OR game_source_corpse_durations_v1('oteryn:item.tibia.i11590')
            IS DISTINCT FROM ARRAY[500000]::BIGINT[] THEN
        RAISE EXCEPTION 'Heoni corpse lifecycle differs from the retained definition';
    END IF;
    IF strpos(body, '''oteryn:item.tibia.i11590''') = 0 THEN
        IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
            RAISE EXCEPTION 'Heoni plain corpse provenance layout changed';
        END IF;
        EXECUTE replace(body, anchor, anchor || '''oteryn:item.tibia.i11590'',');
    END IF;
END
$heoni$;
