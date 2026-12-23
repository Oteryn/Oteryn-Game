-- A Royal Costume hand-in consumes 275 stacks in one pass. Every stack walked the whole
-- inventory twice, and the item guards searched the append-only receipts without an index,
-- so the pass did not fit its deadline and got slower with every hand-in ever made.
-- The checks stay as strict as before; only the way they read custody changes.

-- The item guards find a receipt by its item.
CREATE INDEX IF NOT EXISTS game_quest_callback_consumptions_item
    ON game_quest_callback_consumptions(item_instance_id);

-- One item of game_quest_callback_carried: true only when that walk returns the item with
-- this kind and location. It keeps the walk's limits: no tree over 500 rows, none deeper
-- than 8. It reads each depth once by parent and builds no JSON for the other items.
CREATE OR REPLACE FUNCTION game_quest_callback_carried_at(
    actor UUID, world UUID, selected_item UUID, selected_kind TEXT, selected_location JSONB)
RETURNS BOOLEAN LANGUAGE plpgsql STABLE AS $$
DECLARE
    level UUID[];
    depth INTEGER := 0;
    total INTEGER := 0;
    here BOOLEAN;
    twice BOOLEAN;
    found_item BOOLEAN := false;
BEGIN
    IF selected_kind = 'equipment' THEN
        RETURN EXISTS (SELECT 1 FROM game_character_equipment_slots q
            WHERE q.item_instance_id = $3 AND q.character_id = $1 AND q.world_id = $2
              AND to_jsonb(q) = $5);
    END IF;
    here := CASE selected_kind
        WHEN 'backpack' THEN EXISTS (SELECT 1 FROM game_item_container_slots s
            WHERE s.item_instance_id = $3 AND to_jsonb(s) = $5)
        WHEN 'container' THEN EXISTS (SELECT 1 FROM game_item_container_entries e
            WHERE e.item_instance_id = $3 AND to_jsonb(e) = $5)
        WHEN 'nested' THEN EXISTS (SELECT 1 FROM game_item_nested_entries n
            WHERE n.item_instance_id = $3 AND to_jsonb(n) = $5)
        ELSE false END;
    IF NOT here THEN
        RETURN false;
    END IF;
    SELECT array_agg(s.item_instance_id), bool_or(s.item_instance_id = $3 AND $4 = 'backpack')
      INTO level, here
      FROM game_item_container_slots s WHERE s.character_id = $1 AND s.world_id = $2;
    WHILE level IS NOT NULL LOOP
        total := total + cardinality(level);
        IF depth > 8 OR total > 500 THEN
            RETURN false;
        END IF;
        found_item := found_item OR here;
        SELECT array_agg(c.item), bool_or(c.item = $3 AND c.kind = $4),
               count(*) IS DISTINCT FROM count(DISTINCT c.item)
          INTO level, here, twice
          FROM (
            SELECT e.item_instance_id AS item, 'container' AS kind
              FROM game_item_container_entries e
             WHERE e.parent_item_instance_id = ANY(level) AND e.character_id = $1 AND e.world_id = $2
            UNION ALL
            SELECT e.item_instance_id, 'nested'
              FROM game_item_nested_entries e
             WHERE e.parent_item_instance_id = ANY(level) AND e.world_id = $2
          ) c;
        -- No committed item has two places, and a second one would hide rows from the count.
        IF twice THEN
            RETURN false;
        END IF;
        depth := depth + 1;
    END LOOP;
    RETURN found_item;
END $$;

DO $quest_hand_in_custody$
DECLARE
    change RECORD;
    body TEXT;
BEGIN
    FOR change IN SELECT * FROM (VALUES
        -- Admission: the same proof for one item, without the walk's wide rows.
        ('game_quest_callback_admit()',
$anchor$OR NOT EXISTS(SELECT 1 FROM game_quest_callback_carried(NEW.character_id,i.world_id,i.item_instance_id) c
          WHERE c.item=i.item_instance_id AND c.location=NEW.before_location AND c.kind=NEW.location_kind)$anchor$,
$replacement$OR NOT game_quest_callback_carried_at(NEW.character_id,i.world_id,i.item_instance_id,NEW.location_kind,NEW.before_location)$replacement$),
        -- Completion: a consumed item may have no row in any table the walk reads. The walk
        -- saw only this actor's rows in this world, so the lookups refuse at least as much.
        ('game_quest_callback_complete()',
$anchor$OR (i.quantity=0 AND EXISTS(SELECT 1 FROM game_quest_callback_carried(NEW.character_id,i.world_id,i.item_instance_id) c WHERE c.item=i.item_instance_id))$anchor$,
$replacement$OR (i.quantity=0 AND (EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=i.item_instance_id)
          OR EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id)
          OR EXISTS(SELECT 1 FROM game_item_container_slots WHERE item_instance_id=i.item_instance_id)
          OR EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE item_instance_id=i.item_instance_id)))$replacement$)
    ) AS c(target, anchor, replacement) LOOP
        body := pg_get_functiondef(change.target::regprocedure);
        CONTINUE WHEN strpos(body, change.replacement) > 0;
        IF (length(body)-length(replace(body,change.anchor,'')))/length(change.anchor) <> 1 THEN
            RAISE EXCEPTION 'Quest hand-in custody check changed: %', change.target;
        END IF;
        -- pg_get_functiondef keeps the installed search path and privileges.
        EXECUTE replace(body, change.anchor, change.replacement);
    END LOOP;
    EXECUTE format('ALTER FUNCTION game_quest_callback_carried_at(uuid,uuid,uuid,text,jsonb) SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $quest_hand_in_custody$;
REVOKE ALL ON FUNCTION game_quest_callback_carried_at(UUID,UUID,UUID,TEXT,JSONB) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_callback_carried_at(UUID,UUID,UUID,TEXT,JSONB) TO oteryn_game_runtime;
