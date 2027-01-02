-- Equipped stack splits leave custody and equipment revision unchanged.
-- Both the retained line and the fresh line must prove the same transaction.
DO $migration$
DECLARE old_name text; body text; anchor text;
BEGIN
    SELECT conname INTO STRICT old_name FROM pg_constraint
     WHERE conrelid='game_item_loop_move_lines'::regclass AND contype='c'
       AND pg_get_constraintdef(oid) LIKE '%from_kind <> 8%quantity_after = quantity_before%';
    EXECUTE format('ALTER TABLE game_item_loop_move_lines DROP CONSTRAINT %I',old_name);
    ALTER TABLE game_item_loop_move_lines ADD CHECK (from_kind<>8 OR
        (to_kind IN (1,2,3) AND quantity_after=quantity_before)
        OR (to_kind=9 AND quantity_after>0 AND quantity_after<quantity_before));

    SELECT conname INTO STRICT old_name FROM pg_constraint
     WHERE conrelid='game_item_loop_move_lines'::regclass AND contype='c'
       AND pg_get_constraintdef(oid) LIKE '%from_kind = 9%to_kind = 9%to_kind = 0%';
    EXECUTE format('ALTER TABLE game_item_loop_move_lines DROP CONSTRAINT %I',old_name);
    ALTER TABLE game_item_loop_move_lines ADD CHECK (
        (from_kind=9)=(to_kind=9) OR to_kind=0 OR (from_kind=8 AND to_kind=9));

    body:=pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    anchor:=$old$IF NEW.from_kind = 8 THEN
        IF r.quick_loot_ordinal <> 0 OR r.line_count <> 1
           OR r.operation <> (CASE WHEN NEW.to_kind = 3 THEN 4 ELSE 1 END)$old$;
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'equipment admission changed'; END IF;
    EXECUTE replace(body,anchor,$new$IF NEW.from_kind = 8 THEN
        IF r.quick_loot_ordinal <> 0
           OR (NEW.to_kind <> 9 AND (r.line_count <> 1
               OR r.operation <> (CASE WHEN NEW.to_kind = 3 THEN 4 ELSE 1 END)))
           OR (NEW.to_kind = 9 AND (r.line_count <> 2 OR r.operation NOT IN (3,4)
               OR convert_from(r.intent,'UTF8')::jsonb #> '{request,count}' IS DISTINCT FROM
                  to_jsonb(NEW.quantity_before-NEW.quantity_after)
               OR convert_from(r.intent,'UTF8')::jsonb #> '{request,item}' IS DISTINCT FROM to_jsonb(ARRAY(
                  SELECT get_byte(uuid_send(NEW.item_instance_id),n) FROM generate_series(0,15) n ORDER BY n))))$new$);

    body:=pg_get_functiondef('game_item_loop_line_proven()'::regprocedure);
    anchor:='IF NEW.from_kind = 8 AND (';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'equipment successor changed'; END IF;
    body:=replace(body,anchor,'IF NEW.from_kind = 8 AND NEW.to_kind <> 9 AND (');
    anchor:=$old$RAISE EXCEPTION 'item loop Ground destination differs from its line' USING ERRCODE = '23514';
        END IF;
        RETURN NULL;
    ELSE$old$;
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'equipment destination changed'; END IF;
    EXECUTE replace(body,anchor,left(anchor,-4) || $new$ELSIF NEW.from_kind=8 AND NEW.to_kind=9 THEN
        IF NOT EXISTS (
            SELECT 1 FROM game_character_equipment_slots s
            JOIN game_character_equipment_state e USING (character_id)
            JOIN game_item_loop_move_lines fresh ON fresh.transaction_id=NEW.transaction_id
            WHERE s.character_id=r.character_id AND s.world_id=r.world_id
              AND s.item_instance_id=NEW.item_instance_id AND s.slot=NEW.equipment_slot
              AND e.revision=NEW.equipment_revision_before AND fresh.from_kind=0
              AND fresh.created_xact_id=pg_current_xact_id()
              AND ((r.operation=3 AND fresh.to_kind IN (1,2)) OR (r.operation=4 AND fresh.to_kind=3))
              AND fresh.quantity_after=NEW.quantity_before-NEW.quantity_after
        ) THEN RAISE EXCEPTION 'equipment split requires retained slot and exact fresh line' USING ERRCODE='23514'; END IF;
        RETURN NULL;
    ELSE$new$);
END $migration$;
