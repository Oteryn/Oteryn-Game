-- The source, exact instance, absence of custody and single retirement line
-- remain proven by 3938. A backpack rearrangement is MOVE, not DROP.
DO $migration$
DECLARE
    body text;
    admission constant text := 'NEW.from_kind IN (1,2) AND NEW.to_kind=3 THEN';
    operation constant text := 'NEW.operation=4 AND NEW.line_count=1';
    destination constant text := $old$convert_from(NEW.intent,'UTF8')::jsonb #> '{request,destination,Ground,spatial_position}'
                IS NOT NULL$old$;
BEGIN
    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    IF array_length(string_to_array(body, admission), 1) IS DISTINCT FROM 2 THEN
        RAISE EXCEPTION 'unexpected fragile item admission guard';
    END IF;
    EXECUTE replace(body, admission, 'NEW.from_kind IN (1,2) AND NEW.to_kind IN (1,2,3) THEN');

    body := pg_get_functiondef('game_item_loop_receipt_proven()'::regprocedure);
    IF array_length(string_to_array(body, operation), 1) IS DISTINCT FROM 2
        OR array_length(string_to_array(body, destination), 1) IS DISTINCT FROM 2 THEN
        RAISE EXCEPTION 'unexpected fragile item receipt guard';
    END IF;
    body := replace(body, operation, 'NEW.line_count=1');
    EXECUTE replace(body, destination, $new$(
                (NEW.operation=4 AND convert_from(NEW.intent,'UTF8')::jsonb
                    #> '{request,destination,Ground,spatial_position}' IS NOT NULL)
                OR (NEW.operation=1 AND (
                    convert_from(NEW.intent,'UTF8')::jsonb #> '{request,destination}' = '"MainBackpack"'::jsonb
                    OR jsonb_array_length(convert_from(NEW.intent,'UTF8')::jsonb
                        #> '{request,destination,Container}')=16
                ))
            )$new$);
END $migration$;
