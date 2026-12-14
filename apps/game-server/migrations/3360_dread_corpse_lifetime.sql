-- Migration 3330 installed a permanent terminal stage for the self-decaying dread body.
DO $dread$
DECLARE
    body text := pg_get_functiondef('game_source_corpse_durations_v1(text)'::regprocedure);
    old_case constant text := 'WHEN p_key=''oteryn:item.tibia.i52559'' THEN ''{0}''::BIGINT[]';
BEGIN
    IF strpos(body, old_case) = 0 THEN
        RAISE EXCEPTION 'Expected dread corpse lifetime from migration 3330';
    END IF;
    EXECUTE replace(body, old_case, replace(old_case, '{0}', '{300000}'));
END $dread$;

-- The registry now has hundreds of source cases. Its SQL functions are called
-- repeatedly from mint, stage and retirement proofs in different statements.
-- Plan each immutable lookup once per backend while preserving the registry
-- expressions, including their fallbacks.
DO $corpse_lookup_plans$
DECLARE
    lookup regprocedure;
    definition text;
    expression text;
BEGIN
    FOREACH lookup IN ARRAY ARRAY[
        'game_summer_corpse_chain(text)'::regprocedure,
        'game_source_corpse_durations_v1(text)'::regprocedure
    ] LOOP
        SELECT pg_get_functiondef(oid), prosrc INTO STRICT definition, expression
        FROM pg_proc WHERE oid = lookup AND prolang = (SELECT oid FROM pg_language WHERE lanname = 'sql');
        IF btrim(expression, E' \t\r\n') NOT LIKE 'SELECT CASE%END' THEN
            RAISE EXCEPTION 'Unexpected source corpse lookup body for %', lookup;
        END IF;
        EXECUTE replace(replace(definition, 'LANGUAGE sql', 'LANGUAGE plpgsql'),
                        expression, regexp_replace(expression, 'SELECT CASE', 'BEGIN RETURN CASE') || '; END;');
    END LOOP;
END $corpse_lookup_plans$;
