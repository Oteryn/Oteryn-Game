-- An equipped USE keeps the ordinary item-use receipt, audit, and flask proofs.
ALTER TABLE game_item_use_records
    ADD COLUMN source_equipment_slot SMALLINT,
    ADD COLUMN source_equipment_revision NUMERIC(20,0),
    ALTER COLUMN source_placement_ordinal DROP NOT NULL,
    DROP CONSTRAINT game_item_use_records_source_kind_check,
    DROP CONSTRAINT game_item_use_source_shape,
    ADD CONSTRAINT game_item_use_source_shape CHECK ((
        (source_kind = 1 AND source_parent_item_instance_id IS NOT NULL
            AND source_placement_ordinal IS NOT NULL
            AND num_nonnulls(source_equipment_slot, source_equipment_revision) = 0)
        OR (source_kind = 2 AND source_parent_item_instance_id IS NULL
            AND source_placement_ordinal IS NOT NULL
            AND num_nonnulls(source_equipment_slot, source_equipment_revision) = 0
            AND cause_kind = 470 AND shape = 1 AND source_quantity_before = 1
            AND source_quantity_after = 0 AND source_definition_family = 'Item'
            AND source_definition_production_key = 'oteryn:item.tibia.i29432')
        OR (source_kind = 3 AND source_parent_item_instance_id IS NULL
            AND source_placement_ordinal IS NULL AND cause_kind IN (1, 2)
            AND source_equipment_slot BETWEEN 1 AND 10 AND source_equipment_slot <> 9
            AND source_equipment_revision BETWEEN 1 AND 18446744073709551614)
    ) IS TRUE);

REVOKE ALL ON game_item_use_records FROM PUBLIC;
GRANT SELECT, INSERT ON game_item_use_records TO oteryn_game_runtime;
GRANT SELECT ON game_item_use_records TO oteryn_game_control;

-- Check actual equipment custody at the source mutation, before its occupied row can be removed.
CREATE FUNCTION game_item_use_require_old_equipment() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $body$
DECLARE
    receipt game_item_use_records%ROWTYPE;
BEGIN
    SELECT * INTO receipt FROM game_item_use_records
     WHERE transaction_id = NEW.last_transaction_id AND source_kind = 3
       AND source_item_instance_id = OLD.item_instance_id
       AND created_xact_id = pg_current_xact_id();
    IF NOT FOUND THEN
        RETURN NEW;
    END IF;
    IF OLD.lifecycle <> 1 OR OLD.world_id <> receipt.world_id
        OR OLD.quantity <> receipt.source_quantity_before
        OR NOT EXISTS (
            SELECT 1 FROM game_durability_reconnect_sessions s
             WHERE s.game_session_id = receipt.game_session_id
               AND s.character_id = receipt.character_id AND s.world_id = receipt.world_id
               AND s.current_generation = receipt.expected_session_generation
               AND s.scope_ownership_generation = receipt.runtime_scope_ownership_generation
               AND s.session_state IN (1, 2) AND s.runtime_scope_kind = 1
               AND s.runtime_scope_channel_id = receipt.channel_id
        )
        OR NOT EXISTS (
            SELECT 1 FROM game_character_equipment_slots s
            JOIN game_character_equipment_state es USING (character_id)
             WHERE s.item_instance_id = OLD.item_instance_id
               AND (s.character_id, s.world_id, s.slot, es.revision) =
                   (receipt.character_id, receipt.world_id, receipt.source_equipment_slot, receipt.source_equipment_revision)
        )
    THEN
        RAISE EXCEPTION 'equipped USE requires actual old equipment custody'
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$body$;

CREATE TRIGGER game_item_use_require_old_equipment BEFORE UPDATE ON game_item_instances
    FOR EACH ROW EXECUTE FUNCTION game_item_use_require_old_equipment();
REVOKE ALL ON FUNCTION game_item_use_require_old_equipment() FROM PUBLIC;

-- Keep the shared quantity, definition, outbox, and flask checks for every source shape.
DO $migration$
DECLARE
    body TEXT;
    at INTEGER;
    old_parent TEXT := $old$OR slot_item IS NULL
       OR NOT EXISTS (SELECT 1 FROM game_item_loop_owner(NEW.source_parent_item_instance_id) o
                       WHERE o.owner_character = NEW.character_id AND o.depth BETWEEN 0 AND 7)$old$;
    old_entry TEXT := $old$OR (NEW.source_quantity_after > 0 AND NOT EXISTS ($old$;
    flask_gate TEXT := 'IF NEW.flask_item_instance_id IS NOT NULL THEN';
BEGIN
    EXECUTE format('ALTER FUNCTION game_item_use_require_old_equipment() SET search_path = pg_catalog, %I, pg_temp', current_schema());
    SELECT pg_get_functiondef('game_item_use_consistency_guard()'::regprocedure) INTO STRICT body;
    IF strpos(body, old_parent) = 0 OR strpos(body, old_entry) = 0 OR strpos(body, flask_gate) = 0 THEN
        RAISE EXCEPTION 'missing item USE custody guard';
    END IF;
    body := replace(body, old_parent, $new$
       OR (NEW.source_kind = 1 AND (
           slot_item IS NULL OR NOT EXISTS (
               SELECT 1 FROM game_item_loop_owner(NEW.source_parent_item_instance_id) o
                WHERE o.owner_character = NEW.character_id AND o.depth BETWEEN 0 AND 7
           )
       ))
       OR (NEW.source_kind = 3 AND (
           NOT EXISTS (
               SELECT 1 FROM game_character_equipment_state es
                WHERE es.character_id = NEW.character_id AND es.revision = NEW.source_equipment_revision + 1
                  AND es.last_transaction_id = NEW.transaction_id
           )
           OR (NEW.source_quantity_after = 0 AND EXISTS (
               SELECT 1 FROM game_character_equipment_slots s
                WHERE s.item_instance_id = NEW.source_item_instance_id
           ))
           OR ((NEW.source_quantity_after > 0) IS DISTINCT FROM EXISTS (
               SELECT 1 FROM game_character_equipment_slots s
                WHERE s.item_instance_id = NEW.source_item_instance_id
                  AND (s.character_id, s.world_id, s.slot) =
                      (NEW.character_id, NEW.world_id, NEW.source_equipment_slot)
           ))
       ))$new$);
    body := replace(body, old_entry, 'OR (NEW.source_kind = 1 AND NEW.source_quantity_after > 0 AND NOT EXISTS (');
    body := replace(body, flask_gate, $new$
    IF NEW.source_kind = 3 THEN
        PERFORM game_item_location_exclusive(NEW.source_item_instance_id);
    END IF;

    IF NEW.flask_item_instance_id IS NOT NULL THEN$new$);
    EXECUTE body;

    SELECT pg_get_functiondef('game_equipment_slot_proven()'::regprocedure) INTO STRICT body;
    at := regexp_instr(body, E'\\mBEGIN\\M', 1, 1, 0, 'i');
    IF at = 0 THEN
        RAISE EXCEPTION 'missing equipment slot guard entry';
    END IF;
    EXECUTE overlay(body PLACING $arm$BEGIN
        IF TG_OP = 'DELETE' AND EXISTS (
            SELECT 1 FROM game_item_use_records u
            JOIN game_item_instances i ON i.item_instance_id = u.source_item_instance_id
             WHERE u.source_kind = 3 AND u.source_quantity_after = 0
               AND u.created_xact_id = pg_current_xact_id() AND i.last_transaction_id = u.transaction_id
               AND (u.source_item_instance_id, u.character_id, u.world_id, u.source_equipment_slot) =
                   (OLD.item_instance_id, OLD.character_id, OLD.world_id, OLD.slot)
               AND i.lifecycle = 2 AND i.quantity = 0
        ) THEN RETURN NULL; END IF;
$arm$ FROM at FOR 5);

    SELECT pg_get_functiondef('game_equipment_state_proven()'::regprocedure) INTO STRICT body;
    at := regexp_instr(body, E'\\mBEGIN\\M', 1, 1, 0, 'i');
    IF at = 0 THEN
        RAISE EXCEPTION 'missing equipment state guard entry';
    END IF;
    EXECUTE overlay(body PLACING $arm$BEGIN
        IF NEW.combat_mode IS NOT DISTINCT FROM OLD.combat_mode AND EXISTS (
            SELECT 1 FROM game_item_use_records u
             WHERE u.transaction_id = NEW.last_transaction_id AND u.source_kind = 3
               AND u.created_xact_id = pg_current_xact_id() AND u.character_id = NEW.character_id
               AND u.source_equipment_revision = OLD.revision AND NEW.revision = OLD.revision + 1
        ) THEN RETURN NULL; END IF;
$arm$ FROM at FOR 5);
END;
$migration$;
