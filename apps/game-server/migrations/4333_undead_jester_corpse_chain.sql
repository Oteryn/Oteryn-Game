-- Add the retained Undead Jester corpse to the existing source decay owner.
DO $jester_corpse_chain$
DECLARE
    root CONSTANT TEXT := 'oteryn:item.tibia.i18241';
    stages CONSTANT INTEGER[] := ARRAY[18241,18238,18239,18240];
    lifetimes CONSTANT BIGINT[] := ARRAY[10000,300000,300000,60000]::BIGINT[];
    chain_body TEXT := pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
    lifetime_body TEXT := pg_get_functiondef('game_source_corpse_durations_v1(text)'::regprocedure);
    chain_anchor CONSTANT TEXT := 'WHEN ''oteryn:item.tibia.i54678'' THEN';
    lifetime_anchor CONSTANT TEXT := 'WHEN game_summer_corpse_chain(p_key) IS NOT NULL THEN';
BEGIN
    IF game_summer_corpse_chain(root) = stages
        AND game_source_corpse_durations_v1(root) = lifetimes THEN
        RETURN;
    END IF;
    IF game_summer_corpse_chain(root) IS NOT NULL
        OR game_source_corpse_durations_v1(root) IS NOT NULL
        OR (length(chain_body)-length(replace(chain_body,chain_anchor,'')))/length(chain_anchor) <> 1
        OR (length(lifetime_body)-length(replace(lifetime_body,lifetime_anchor,'')))/length(lifetime_anchor) <> 1
    THEN
        RAISE EXCEPTION 'Undead Jester corpse registry predecessor changed';
    END IF;
    EXECUTE replace(chain_body, chain_anchor,
        format(E'WHEN %L THEN %L::INTEGER[]\n  ', root, stages) || chain_anchor);
    EXECUTE replace(lifetime_body, lifetime_anchor,
        format(E'WHEN p_key=%L THEN %L::BIGINT[]\n  ', root, lifetimes) || lifetime_anchor);
    IF game_summer_corpse_chain(root) IS DISTINCT FROM stages
        OR game_source_corpse_durations_v1(root) IS DISTINCT FROM lifetimes THEN
        RAISE EXCEPTION 'Undead Jester corpse policy did not install';
    END IF;
END $jester_corpse_chain$;
