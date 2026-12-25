-- The typed fluid check of 3826 accepted a hand-in of exactly one vessel. Bozo takes 18 vials
-- of wine in one hand-in, so COMMIT refused it every time and the Quest could not continue.
-- The check now asks for the exact authored count; subtype, custody and retirement stay.
DO $migration$
DECLARE body TEXT; edit RECORD;
BEGIN
    body:=pg_get_functiondef('game_quest_reward_complete()'::regprocedure);
    IF strpos(body,'jsonb_typeof(expected->''count'')')=0 THEN
        FOR edit IN SELECT * FROM (VALUES
            ($old$            OR (expected->>'count')::NUMERIC IS DISTINCT FROM 1 THEN
            RAISE EXCEPTION 'invalid quest reward typed fluid input'$old$,
             $new$            OR jsonb_typeof(expected->'count') IS DISTINCT FROM 'number'
            OR (expected->>'count')::NUMERIC NOT BETWEEN 1 AND 100
            OR (expected->>'count')::NUMERIC <> trunc((expected->>'count')::NUMERIC) THEN
            RAISE EXCEPTION 'invalid quest reward typed fluid input'$new$),
            ($old$        IF actual<>1 THEN
            RAISE EXCEPTION 'quest reward lacks exact typed fluid debit'$old$,
             $new$        IF actual<>(expected->>'count')::NUMERIC THEN
            RAISE EXCEPTION 'quest reward lacks exact typed fluid debit'$new$)
        ) v(old,new) LOOP
            IF (length(body)-length(replace(body,edit.old,'')))/length(edit.old)<>1 THEN
                RAISE EXCEPTION 'quest reward fluid guard changed: %',edit.old;
            END IF;
            body:=replace(body,edit.old,edit.new);
        END LOOP;
        EXECUTE body;
    END IF;
END $migration$;
