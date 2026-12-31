-- The slot of an item that this command just placed in a container on the Ground (5343).
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_item_container_sort_admit()'::regprocedure);
    old := $old$              AND h.world=NEW.world_id
        ) THEN$old$;
    new := $new$              AND h.world=NEW.world_id
        ) AND NOT EXISTS (
            SELECT 1 FROM game_item_loop_move_receipts r
            CROSS JOIN LATERAL game_ground_container_held(r.transaction_id,(v_entry->>'item')::uuid) h
            WHERE r.game_session_id=NEW.game_session_id AND r.command_id=NEW.command_id
              AND r.created_xact_id=pg_current_xact_id() AND r.character_id=NEW.character_id
              AND r.world_id=NEW.world_id AND h.depth>=1
        ) THEN$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'container sort admission has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
