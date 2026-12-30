-- The party of the killer may take single corpse entries inside the window, like quick loot (0227).
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_item_transfer_consistency_guard()'::regprocedure);
    old := $old$IF corpse_top IS NOT NULL AND NEW.character_id IS DISTINCT FROM corpse_top$old$;
    new := old || $new$
           AND NOT EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id)
               WHERE a.character_id=corpse_top AND b.character_id=NEW.character_id)$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'corpse TRANSFER window guard has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;

-- A depot withdrawal goes where Obtain says, so also into a carried container (0157 allowed the
-- main backpack only).
DO $migration$
DECLARE c TEXT;
BEGIN
    SELECT conname INTO STRICT c FROM pg_constraint
     WHERE conrelid = 'game_item_loop_move_lines'::regclass AND contype = 'c'
       AND position('from_kind <> 4' IN pg_get_constraintdef(oid)) > 0;
    EXECUTE format('ALTER TABLE game_item_loop_move_lines DROP CONSTRAINT %I', c);
END $migration$;
ALTER TABLE game_item_loop_move_lines
    ADD CHECK (from_kind <> 4 OR to_kind IN (0,1,2));
