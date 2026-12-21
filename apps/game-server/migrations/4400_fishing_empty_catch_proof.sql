-- Empty catches from dirty water and the projected river share the fenced craft writer.
-- Preserve the river's exact decay proof while admitting the dirty-water receipt.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    previous CONSTANT TEXT := $old$AND r.transformed_item_id=13988
            AND t.state_item_id=13988 AND t.decay_states=ARRAY[13989]::bigint[]
            AND t.decay_delays=ARRAY[1200000]::bigint[]$old$;
    updated CONSTANT TEXT := $new$AND (
                (r.transformed_item_id=13988 AND t.state_item_id=13988
                    AND t.decay_states=ARRAY[13989]::bigint[]
                    AND t.decay_delays=ARRAY[1200000]::bigint[])
                OR (r.transformed_item_id IN (12558,12559,12560)
                    AND t.state_item_id=r.transformed_item_id)
            )$new$;
BEGIN
    IF (length(body)-length(replace(body,previous,'')))/length(previous)<>1 THEN
        RAISE EXCEPTION 'unexpected empty fishing catch proof';
    END IF;
    EXECUTE replace(body,previous,updated);
END $migration$;
