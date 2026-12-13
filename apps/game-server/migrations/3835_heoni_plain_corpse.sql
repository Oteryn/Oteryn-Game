-- The pinned Item XML gives Heoni the same 500-second terminal Ground form as Glitterscale.
DO $heoni$
DECLARE
    body TEXT;
    anchor TEXT;
BEGIN
    body := pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
    anchor := 'WHEN ''oteryn:item.tibia.i11589'' THEN ARRAY[11589]';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Heoni corpse chain registry layout changed';
    END IF;
    EXECUTE replace(body, anchor, anchor ||
        ' WHEN ''oteryn:item.tibia.i11590'' THEN ARRAY[11590]');

    body := pg_get_functiondef('game_source_corpse_durations_v1(text)'::regprocedure);
    anchor := 'WHEN p_key=''oteryn:item.tibia.i11589'' THEN ARRAY[500000]::BIGINT[]';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Heoni corpse duration registry layout changed';
    END IF;
    EXECUTE replace(body, anchor, anchor ||
        ' WHEN p_key=''oteryn:item.tibia.i11590'' THEN ARRAY[500000]::BIGINT[]');

    body := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    anchor := 'IN (''oteryn:item.tibia.i11589'',';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Heoni plain corpse provenance layout changed';
    END IF;
    EXECUTE replace(body, anchor, anchor || '''oteryn:item.tibia.i11590'',');
END
$heoni$;
