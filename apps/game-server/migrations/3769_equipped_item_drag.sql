-- I01-EQUIP: the ordinary item-loop receipt may detach one whole equipped item.
-- Keep both the current equipment predecessor and the selected destination in the
-- same receipt and physical transaction.
DO $migration$
DECLARE source_check TEXT; ground_check TEXT;
BEGIN
    SELECT conname INTO STRICT source_check FROM pg_constraint
     WHERE conrelid = 'game_item_loop_move_lines'::regclass AND contype = 'c'
       AND pg_get_constraintdef(oid) = 'CHECK ((from_kind = ANY (ARRAY[0, 1, 2, 3, 4, 5, 6, 7, 9])))';
    SELECT conname INTO STRICT ground_check FROM pg_constraint
     WHERE conrelid = 'game_item_loop_move_lines'::regclass AND contype = 'c'
       AND pg_get_constraintdef(oid) = 'CHECK (((to_kind <> 3) OR (from_kind = ANY (ARRAY[0, 1, 2, 3]))))';
    EXECUTE format('ALTER TABLE game_item_loop_move_lines DROP CONSTRAINT %I, DROP CONSTRAINT %I',
                   source_check, ground_check);
END $migration$;

ALTER TABLE game_item_loop_move_lines
    ADD COLUMN equipment_slot SMALLINT CHECK (equipment_slot BETWEEN 1 AND 10 AND equipment_slot <> 9),
    ADD COLUMN equipment_revision_before NUMERIC(20,0) CHECK (equipment_revision_before > 0),
    ADD CHECK (from_kind IN (0,1,2,3,4,5,6,7,8,9)),
    ADD CHECK (to_kind <> 3 OR from_kind IN (0,1,2,3,8)),
    ADD CHECK ((from_kind = 8) = (equipment_slot IS NOT NULL)),
    ADD CHECK ((from_kind = 8) = (equipment_revision_before IS NOT NULL)),
    ADD CHECK (from_kind <> 8 OR (to_kind IN (1,2,3) AND quantity_after = quantity_before));

-- Reassert the existing line-table grants for the added custody evidence.
REVOKE ALL ON TABLE game_item_loop_move_lines FROM PUBLIC;
GRANT SELECT, INSERT ON TABLE game_item_loop_move_lines TO oteryn_game_runtime;
GRANT SELECT ON TABLE game_item_loop_move_lines TO oteryn_game_control;

DO $migration$
DECLARE body TEXT; marker TEXT; arm TEXT; name TEXT;
BEGIN
    -- Use the existing frozen-budget guard and immutable snapshot for drag custody.
    body := pg_get_functiondef('game_item_loop_frozen_timed_shape(game_item_loop_move_lines)'::regprocedure);
    marker := 'l.from_kind IN(1,2,3,4,5,6,7)';
    IF strpos(body, marker) = 0 THEN RAISE EXCEPTION 'missing frozen budget source admission'; END IF;
    EXECUTE replace(body, marker, 'l.from_kind IN(1,2,3,4,5,6,7,8)');

    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    marker := '    IF NEW.from_kind = 4 THEN';
    IF strpos(body, marker) = 0 THEN RAISE EXCEPTION 'missing item-loop source admission'; END IF;
    EXECUTE replace(body, marker, $arm$    IF NEW.from_kind = 8 THEN
        IF r.quick_loot_ordinal <> 0 OR r.line_count <> 1
           OR r.operation <> (CASE WHEN NEW.to_kind = 3 THEN 4 ELSE 1 END)
           OR NOT EXISTS (
                SELECT 1 FROM game_character_equipment_slots s
                JOIN game_character_equipment_state e USING (character_id)
                WHERE s.character_id = r.character_id AND s.world_id = r.world_id
                  AND s.item_instance_id = NEW.item_instance_id AND s.slot = NEW.equipment_slot
                  AND e.revision = NEW.equipment_revision_before
           ) THEN
            RAISE EXCEPTION 'equipment drag requires the exact current equipment source' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
$arm$ || marker);

    -- A named-House destination still uses its existing reach and reclaim proof.
    body := pg_get_functiondef('game_house_container_line_admit(game_item_loop_move_lines)'::regprocedure);
    marker := 'OR EXISTS(SELECT 1 FROM game_item_timed_states WHERE item_instance_id=l.item_instance_id)';
    IF strpos(body, marker) = 0 THEN RAISE EXCEPTION 'missing House timed-state guard'; END IF;
    body := replace(body, marker,
        'OR (EXISTS(SELECT 1 FROM game_item_timed_states WHERE item_instance_id=l.item_instance_id) AND (l.from_kind<>8 OR NOT game_item_loop_frozen_timed_shape(l)))');
    marker := 'IF owner=p.character_id AND dep>=1 AND l.from_kind IN(1,2,9) THEN';
    IF strpos(body, marker) = 0 THEN RAISE EXCEPTION 'missing House carried-source admission'; END IF;
    body := replace(body, marker, $arm$IF l.from_kind=8 THEN
        IF r.quick_loot_ordinal<>0 OR r.line_count<>1 OR r.operation<>1 THEN
            RAISE EXCEPTION 'House equipment drag requires a single move' USING ERRCODE='23514';
        END IF;
        SELECT to_jsonb(s) INTO loc FROM game_character_equipment_slots s
        JOIN game_character_equipment_state e USING(character_id)
        WHERE s.character_id=p.character_id AND s.world_id=p.world_id
          AND s.item_instance_id=l.item_instance_id AND s.slot=l.equipment_slot
          AND e.revision=l.equipment_revision_before;
        owner := p.character_id;
        dep := 1;
     ELS$arm$ || marker);
    EXECUTE body;

    -- Extend the installed proofs so equipment detach and revision advance are only
    -- possible for the exact line, and that line cannot commit without both changes.
    FOREACH name IN ARRAY ARRAY['game_equipment_slot_proven', 'game_equipment_state_proven',
                                  'game_item_loop_line_proven'] LOOP
        body := pg_get_functiondef(format('%I()', name)::regprocedure);
        IF strpos(body, 'BEGIN') = 0 THEN RAISE EXCEPTION 'missing equipment drag proof entry %', name; END IF;
        CASE name
        WHEN 'game_equipment_slot_proven' THEN arm := $arm$
            IF TG_OP = 'DELETE' THEN
                IF EXISTS (
                    SELECT 1 FROM game_item_loop_move_lines drag_line
                    JOIN game_item_loop_move_receipts drag_receipt USING (transaction_id)
                    JOIN game_item_instances drag_item
                      ON drag_item.item_instance_id = drag_line.item_instance_id
                     AND drag_item.last_transaction_id = drag_line.transaction_id
                    WHERE drag_line.from_kind = 8 AND drag_line.equipment_slot = OLD.slot
                      AND drag_line.item_instance_id = OLD.item_instance_id
                      AND drag_receipt.character_id = OLD.character_id AND drag_receipt.world_id = OLD.world_id
                      AND drag_line.created_xact_id = pg_current_xact_id()
                      AND drag_receipt.created_xact_id = pg_current_xact_id()
                ) THEN RETURN NULL; END IF;
            END IF;
$arm$;
        WHEN 'game_equipment_state_proven' THEN arm := $arm$
            IF NEW.combat_mode IS NOT DISTINCT FROM OLD.combat_mode AND EXISTS (
                SELECT 1 FROM game_item_loop_move_lines drag_line
                JOIN game_item_loop_move_receipts drag_receipt USING (transaction_id)
                WHERE drag_line.from_kind = 8 AND drag_line.equipment_revision_before = OLD.revision
                  AND NEW.revision = OLD.revision + 1
                  AND drag_receipt.transaction_id = NEW.last_transaction_id
                  AND drag_receipt.character_id = NEW.character_id
                  AND drag_line.created_xact_id = pg_current_xact_id()
                  AND drag_receipt.created_xact_id = pg_current_xact_id()
            ) THEN RETURN NULL; END IF;
$arm$;
        WHEN 'game_item_loop_line_proven' THEN arm := $arm$
            IF NEW.from_kind = 8 AND (
                EXISTS (SELECT 1 FROM game_character_equipment_slots drag_slot
                        WHERE drag_slot.item_instance_id = NEW.item_instance_id)
                OR NOT EXISTS (
                    SELECT 1 FROM game_item_loop_move_receipts drag_receipt
                    JOIN game_character_equipment_state drag_state USING (character_id)
                    WHERE drag_receipt.transaction_id = NEW.transaction_id
                      AND drag_state.revision = NEW.equipment_revision_before + 1
                      AND drag_state.last_transaction_id = NEW.transaction_id
                )
            ) THEN
                RAISE EXCEPTION 'equipment drag lacks exact equipment successor' USING ERRCODE = '23514';
            END IF;
$arm$;
        END CASE;
        EXECUTE regexp_replace(body, '\mBEGIN\M', 'BEGIN' || arm);
    END LOOP;
END $migration$;
