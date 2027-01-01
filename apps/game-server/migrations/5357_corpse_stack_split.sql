-- Single-unit command-9 pickup. Keep the original live item in its corpse.
-- Both admission paths still pass the same scope, origin and loot-rights predicate.
DO $migration$
DECLARE old_name text; body text; anchor text;
BEGIN
    SELECT conname INTO STRICT old_name FROM pg_constraint
    WHERE conrelid='game_item_loop_move_lines'::regclass AND contype='c'
      AND pg_get_constraintdef(oid) LIKE '%from_kind <> 5%to_kind%';
    EXECUTE format('ALTER TABLE game_item_loop_move_lines DROP CONSTRAINT %I',old_name);
    ALTER TABLE game_item_loop_move_lines ADD CHECK (
        from_kind<>5 OR to_kind IN (0,1,2)
        OR (to_kind=9 AND quantity_after>0 AND quantity_after=quantity_before-1));

    SELECT conname INTO STRICT old_name FROM pg_constraint
    WHERE conrelid='game_item_loop_move_lines'::regclass AND contype='c'
      AND pg_get_constraintdef(oid) LIKE '%from_kind = 9%to_kind = 9%to_kind = 0%from_kind = 8%';
    EXECUTE format('ALTER TABLE game_item_loop_move_lines DROP CONSTRAINT %I',old_name);
    ALTER TABLE game_item_loop_move_lines ADD CHECK (
        (from_kind=9)=(to_kind=9) OR to_kind=0 OR (from_kind IN (5,8) AND to_kind=9));

    body:=pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    anchor:=$old$IF NEW.from_kind = 5 THEN
        IF r.quick_loot_ordinal = 0 OR NOT EXISTS (
            SELECT 1 FROM game_item_ground_locations cg$old$;
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'corpse admission changed'; END IF;
    EXECUTE replace(body,anchor,$new$IF NEW.from_kind = 5 THEN
        IF NEW.to_kind=9 THEN
            IF r.quick_loot_ordinal<>0 OR r.operation<>5 OR r.line_count<>2
               OR convert_from(r.intent,'UTF8')::jsonb #> '{request,count}' IS DISTINCT FROM '1'::jsonb
               OR convert_from(r.intent,'UTF8')::jsonb #> '{request,item}' IS DISTINCT FROM to_jsonb(ARRAY(
                  SELECT get_byte(uuid_send(NEW.item_instance_id),byte_offset) FROM generate_series(0,15) byte_offset ORDER BY byte_offset))
               OR NOT EXISTS (
                    SELECT 1 FROM game_item_corpse_container_entries e
                    JOIN game_item_ground_locations floor_row ON floor_row.item_instance_id=e.parent_item_instance_id AND floor_row.world_id=e.world_id
                    WHERE e.item_instance_id=NEW.item_instance_id AND e.world_id=r.world_id AND floor_row.stack_ordinal IS NOT NULL
                      AND octet_length(floor_row.spatial_position)=10
                      AND convert_from(r.intent,'UTF8')::jsonb->'corpse'=to_jsonb(ARRAY(
                          SELECT get_byte(uuid_send(floor_row.item_instance_id),byte_offset) FROM generate_series(0,15) byte_offset ORDER BY byte_offset))
                      AND convert_from(r.intent,'UTF8')::jsonb->'cell'=to_jsonb(ARRAY(
                          SELECT get_byte(floor_row.spatial_position,byte_offset) FROM generate_series(0,9) byte_offset ORDER BY byte_offset))
               ) THEN
                RAISE EXCEPTION 'split requires exact corpse, cell and item' USING ERRCODE='23514';
            END IF;
        ELSIF r.quick_loot_ordinal=0 THEN
            RAISE EXCEPTION 'whole corpse move requires quick loot' USING ERRCODE='23514';
        END IF;
        IF NOT EXISTS (
            SELECT 1 FROM game_item_ground_locations cg$new$);

    body:=pg_get_functiondef('game_item_loop_line_proven()'::regprocedure);
    anchor:='ELSIF NEW.from_kind=8 AND NEW.to_kind=9 THEN';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'retained custody proof changed'; END IF;
    EXECUTE replace(body,anchor,$new$ELSIF NEW.from_kind=5 AND NEW.to_kind=9 THEN
        IF NOT EXISTS (
            SELECT 1 FROM game_item_corpse_container_entries e0
            JOIN game_item_ground_locations g0 ON g0.item_instance_id=e0.parent_item_instance_id AND g0.world_id=e0.world_id
            JOIN game_item_loop_move_lines receiver ON receiver.transaction_id=NEW.transaction_id
            JOIN game_item_container_entries dest ON dest.item_instance_id=receiver.item_instance_id
            JOIN game_item_container_slots bag ON bag.item_instance_id=dest.parent_item_instance_id
            WHERE e0.item_instance_id=NEW.item_instance_id AND e0.world_id=r.world_id
              AND convert_from(r.intent,'UTF8')::jsonb->'corpse'=to_jsonb(ARRAY(
                  SELECT get_byte(uuid_send(g0.item_instance_id),byte_offset) FROM generate_series(0,15) byte_offset ORDER BY byte_offset))
              AND dest.world_id=r.world_id AND dest.character_id=r.character_id
              AND bag.character_id=r.character_id AND bag.world_id=r.world_id
              AND receiver.created_xact_id=pg_current_xact_id()
              AND ((receiver.from_kind=0 AND receiver.to_kind=1)
                  OR (receiver.from_kind=9 AND receiver.to_kind=9))
              AND receiver.quantity_after=receiver.quantity_before+1
        ) THEN RAISE EXCEPTION 'corpse split requires retained source and one backpack unit' USING ERRCODE='23514'; END IF;
        RETURN NULL;
    $new$ || anchor);
END $migration$;
