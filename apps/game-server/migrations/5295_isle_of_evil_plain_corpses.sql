-- Crystal 201189f8 data/items/items.xml:25581-25604. Like Heoni (3835),
-- each plain Ground body retires after one 500-second stage.
DO $isle_corpses$
DECLARE
    chain_body TEXT := pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
    lifetime_body TEXT := pg_get_functiondef('game_source_corpse_durations_v1(text)'::regprocedure);
    plain_body TEXT := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    chain_anchor CONSTANT TEXT := 'WHEN ''oteryn:item.tibia.i11590'' THEN ARRAY[11590]';
    lifetime_anchor CONSTANT TEXT := 'WHEN p_key=''oteryn:item.tibia.i11590'' THEN ARRAY[500000]::BIGINT[]';
    plain_anchor CONSTANT TEXT := '''oteryn:item.tibia.i11590'',';
    item_key TEXT;
BEGIN
    IF (length(chain_body)-length(replace(chain_body,chain_anchor,'')))/length(chain_anchor) <> 1
        OR (length(lifetime_body)-length(replace(lifetime_body,lifetime_anchor,'')))/length(lifetime_anchor) <> 1
        OR (length(plain_body)-length(replace(plain_body,plain_anchor,'')))/length(plain_anchor) <> 1
    THEN
        RAISE EXCEPTION 'Isle of Evil corpse registry predecessor changed';
    END IF;
    FOR item IN 9402..9407 LOOP
        item_key := 'oteryn:item.tibia.i' || item;
        IF game_summer_corpse_chain(item_key) = ARRAY[item]
            AND game_source_corpse_durations_v1(item_key) = ARRAY[500000]::BIGINT[]
            AND strpos(plain_body,quote_literal(item_key)) > 0 THEN
            CONTINUE;
        END IF;
        IF game_summer_corpse_chain(item_key) IS NOT NULL
            OR game_source_corpse_durations_v1(item_key) IS NOT NULL
            OR strpos(plain_body,quote_literal(item_key)) > 0 THEN
            RAISE EXCEPTION 'Conflicting corpse policy for %', item_key;
        END IF;
        chain_body := replace(chain_body, chain_anchor,
            format('WHEN %L THEN ARRAY[%s] ', item_key, item) || chain_anchor);
        lifetime_body := replace(lifetime_body, lifetime_anchor,
            format('WHEN p_key=%L THEN ARRAY[500000]::BIGINT[] ', item_key) || lifetime_anchor);
        plain_body := replace(plain_body, plain_anchor, quote_literal(item_key) || ',' || plain_anchor);
    END LOOP;
    EXECUTE chain_body;
    EXECUTE lifetime_body;
    EXECUTE plain_body;
    FOR item IN 9402..9407 LOOP
        item_key := 'oteryn:item.tibia.i' || item;
        IF game_summer_corpse_chain(item_key) IS DISTINCT FROM ARRAY[item]
            OR game_source_corpse_durations_v1(item_key) IS DISTINCT FROM ARRAY[500000]::BIGINT[] THEN
            RAISE EXCEPTION 'Corpse policy did not install for %', item_key;
        END IF;
    END LOOP;
END $isle_corpses$;
