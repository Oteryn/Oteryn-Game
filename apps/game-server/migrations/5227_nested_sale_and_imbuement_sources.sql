-- Crystal 201189f8 sells an item to an NPC (npc.cpp onPlayerSellItem) and takes the astral
-- sources of an imbuement (player.cpp removeItemOfType) out of every carried bag, over as many
-- stacks as it needs. The trade and imbuement guards knew only entries of the main backpack.
-- A line or material without a source parent keeps its exact old meaning and its old checks, so
-- a server without this change keeps working on this schema. Only bags inside the main backpack
-- are a source: an equipped quiver and the inboxes are not.
ALTER TABLE game_npc_trade_lines
    ADD COLUMN IF NOT EXISTS source_parent_item_instance_id UUID
        CONSTRAINT game_npc_trade_lines_source_parent_fkey REFERENCES game_item_instances(item_instance_id)
        CONSTRAINT game_npc_trade_lines_source_parent_check
            CHECK (source_parent_item_instance_id IS NULL OR line_kind = 3);

-- The audit event of one imbuement holds 22 items: the target, the coins and their change, and
-- at most 18 material stacks. The three source kinds are checked by game_item_imbuement_admit.
ALTER TABLE game_item_imbuement_records DROP CONSTRAINT game_item_imbuement_records_check;
ALTER TABLE game_item_imbuement_records ADD CONSTRAINT game_item_imbuement_records_check CHECK (
    (action = 1 AND jsonb_array_length(materials) BETWEEN 1 AND 18
     AND fee_gold_units = CASE tier WHEN 1 THEN 7500 WHEN 2 THEN 60000 ELSE 250000 END
     AND output_definition_family IS NULL AND output_production_key IS NULL AND output_revision_ref IS NULL)
 OR (action = 2 AND jsonb_array_length(materials) = 0 AND fee_gold_units = 15000
     AND output_definition_family IS NULL AND output_production_key IS NULL AND output_revision_ref IS NULL)
 OR (action = 3 AND tier IN (2, 3) AND jsonb_array_length(materials) BETWEEN 1 AND 18
     AND fee_gold_units = CASE tier WHEN 2 THEN 60000 ELSE 250000 END
     AND output_definition_family = 'Item' AND output_production_key IS NOT NULL AND output_revision_ref IS NOT NULL)
) NOT VALID;

-- Whether p_bag lies in this character's main backpack, at most seven bags deep. The backpack
-- itself is not a bag: its entries are direct sources.
CREATE OR REPLACE FUNCTION game_item_backpack_bag(p_character UUID, p_world UUID, p_bag UUID)
RETURNS BOOLEAN LANGUAGE plpgsql STABLE AS $$
DECLARE
    bag UUID := p_bag;
BEGIN
    FOR hop IN 1..7 LOOP
        IF EXISTS (SELECT 1 FROM game_item_container_entries e
                     JOIN game_item_container_slots s
                       ON s.character_id = e.character_id AND s.item_instance_id = e.parent_item_instance_id
                    WHERE e.item_instance_id = bag AND e.character_id = p_character
                      AND e.world_id = p_world AND s.world_id = p_world) THEN
            RETURN true;
        END IF;
        SELECT n.parent_item_instance_id INTO bag FROM game_item_nested_entries n
         WHERE n.item_instance_id = bag AND n.world_id = p_world;
        IF NOT FOUND THEN
            RETURN false;
        END IF;
    END LOOP;
    RETURN false;
END $$;

DO $nested_sources$
DECLARE
    change RECORD;
    body TEXT;
BEGIN
    FOR change IN SELECT * FROM (VALUES
        -- The display order holds inside one bag. Two bags have no common ordinals.
        ('game_npc_trade_consistency_guard()',
$anchor$(p.placement_ordinal<=l.placement_ordinal OR p.quantity_after<>0)$anchor$,
$replacement$((p.source_parent_item_instance_id IS NOT DISTINCT FROM l.source_parent_item_instance_id
      AND p.placement_ordinal<=l.placement_ordinal) OR p.quantity_after<>0)$replacement$),
        ('game_npc_trade_consistency_guard()',
$anchor$                         AND p.line_kind = 3 AND l.line_kind = 3
                         AND p.line_ordinal < l.line_ordinal
$anchor$,
$replacement$                         AND p.line_kind = 3 AND l.line_kind = 3
                         AND p.line_ordinal < l.line_ordinal
                         AND p.source_parent_item_instance_id IS NOT DISTINCT FROM l.source_parent_item_instance_id
$replacement$),
        -- The coins follow the highest entry of the backpack; an ordinal of a bag is not one.
        ('game_npc_trade_consistency_guard()',
$anchor$WHERE l.transaction_id = NEW.transaction_id AND l.line_kind IN (1, 3)), 0)$anchor$,
$replacement$WHERE l.transaction_id = NEW.transaction_id AND l.line_kind IN (1, 3)
                  AND l.source_parent_item_instance_id IS NULL), 0)$replacement$),
        ('game_npc_trade_consistency_guard()',
$anchor$                        EXISTS (SELECT 1 FROM game_item_container_entries c
                                 WHERE c.parent_item_instance_id = l.item_instance_id)
$anchor$,
$replacement$                        EXISTS (SELECT 1 FROM game_item_container_entries c
                                 WHERE c.parent_item_instance_id = l.item_instance_id)
                     OR EXISTS (SELECT 1 FROM game_item_nested_entries c
                                 WHERE c.parent_item_instance_id = l.item_instance_id)
$replacement$),
        -- A source bag belongs to a sold plain item only, never to an equipped one, and lies in
        -- the backpack of the seller.
        ('game_npc_trade_consistency_guard()',
$anchor$                -- A MINT: a fresh item of this transaction.
$anchor$,
$replacement$                OR (l.source_parent_item_instance_id IS NOT NULL AND (
                        NEW.side <> 2 OR l.line_kind <> 3
                     OR EXISTS (SELECT 1 FROM game_npc_trade_equipment_burns q
                                 WHERE q.transaction_id = l.transaction_id
                                   AND q.item_instance_id = l.item_instance_id)
                     OR EXISTS (SELECT 1 FROM game_item_tiers x WHERE x.item_instance_id = l.item_instance_id)
                     OR EXISTS (SELECT 1 FROM game_item_imbuements x WHERE x.item_instance_id = l.item_instance_id)
                     OR EXISTS (SELECT 1 FROM game_item_bindings x WHERE x.item_instance_id = l.item_instance_id)
                     OR NOT game_item_backpack_bag(NEW.character_id, NEW.world_id,
                                                   l.source_parent_item_instance_id)))
                -- A MINT: a fresh item of this transaction.
$replacement$),
        ('game_npc_trade_consistency_guard()',
$anchor$                        EXISTS (SELECT 1 FROM game_item_container_entries e
                                 WHERE e.item_instance_id = l.item_instance_id)
$anchor$,
$replacement$                        EXISTS (SELECT 1 FROM game_item_container_entries e
                                 WHERE e.item_instance_id = l.item_instance_id)
                     OR EXISTS (SELECT 1 FROM game_item_nested_entries e
                                 WHERE e.item_instance_id = l.item_instance_id)
$replacement$),
        ('game_npc_trade_consistency_guard()',
$anchor$                           AND e.placement_ordinal = l.placement_ordinal
                           AND (l.line_kind IN (1, 3)
                                OR e.placed_transaction_id = NEW.transaction_id)))
$anchor$,
$replacement$                           AND e.placement_ordinal = l.placement_ordinal
                           AND l.source_parent_item_instance_id IS NULL
                           AND (l.line_kind IN (1, 3)
                                OR e.placed_transaction_id = NEW.transaction_id))
                    AND NOT EXISTS (
                        SELECT 1 FROM game_item_nested_entries e
                         WHERE e.item_instance_id = l.item_instance_id
                           AND e.world_id = NEW.world_id
                           AND e.parent_item_instance_id = l.source_parent_item_instance_id
                           AND e.placement_ordinal = l.placement_ordinal))
$replacement$),
        -- One sell-all takes at most 20 stacks, so only a full one may leave stock. A sell-all
        -- that names a bag also leaves nothing in a bag; one of an older server names none.
        ('game_npc_trade_consistency_guard()',
$anchor$       -- A sell-all leaves no live default stack of the item in this backpack.
       OR (NEW.sell_all AND EXISTS (
$anchor$,
$replacement$       OR (NEW.sell_all AND item_kind_lines < 20
           AND EXISTS (SELECT 1 FROM game_npc_trade_lines l
                        WHERE l.transaction_id = NEW.transaction_id
                          AND l.source_parent_item_instance_id IS NOT NULL)
           AND EXISTS (
        WITH RECURSIVE carried(item, depth) AS (
            SELECT e.item_instance_id, 1 FROM game_item_container_entries e
             WHERE e.parent_item_instance_id = NEW.backpack_item_instance_id
            UNION ALL
            SELECT n.item_instance_id, c.depth + 1 FROM carried c
              JOIN game_item_nested_entries n ON n.parent_item_instance_id = c.item
             WHERE c.depth < 8)
        SELECT 1 FROM carried c JOIN game_item_instances i ON i.item_instance_id = c.item
         WHERE c.depth > 1
           AND i.lifecycle = 1
           AND COALESCE((SELECT f.fluid_subtype FROM game_item_fluid_states f
                         WHERE f.item_instance_id=i.item_instance_id),0)
               = COALESCE(NEW.fluid_subtype,0)
           AND (i.definition_family, i.definition_production_key, i.definition_revision_ref)
               = (NEW.item_definition_family, NEW.item_definition_production_key,
                  NEW.item_definition_revision_ref)
           AND NOT EXISTS (SELECT 1 FROM game_item_nested_entries n
                            WHERE n.parent_item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_timed_states t
                            WHERE t.item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_tiers r
                            WHERE r.item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_bindings o
                            WHERE o.item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_imbuements m
                            WHERE m.item_instance_id = i.item_instance_id)))
       -- A sell-all leaves no live default stack of the item in this backpack.
       OR (NEW.sell_all AND item_kind_lines < 20 AND EXISTS (
$replacement$),
        -- The daily reward guard refuses the sale of a bound item, so it is no stock either.
        ('game_npc_trade_consistency_guard()',
$anchor$           AND NOT EXISTS (SELECT 1 FROM game_item_tiers t
                            WHERE t.item_instance_id = i.item_instance_id)
$anchor$,
$replacement$           AND NOT EXISTS (SELECT 1 FROM game_item_tiers t
                            WHERE t.item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_nested_entries n
                            WHERE n.parent_item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_bindings o
                            WHERE o.item_instance_id = i.item_instance_id)
$replacement$),
        -- A line or material of a bag never proves the removal of a backpack entry.
        ('game_item_container_entry_removal_proven()',
$anchor$           AND l.placement_ordinal = OLD.placement_ordinal
           AND t.character_id = OLD.character_id
           AND t.backpack_item_instance_id = OLD.parent_item_instance_id
$anchor$,
$replacement$           AND l.placement_ordinal = OLD.placement_ordinal
           AND l.source_parent_item_instance_id IS NULL
           AND t.character_id = OLD.character_id
           AND t.backpack_item_instance_id = OLD.parent_item_instance_id
$replacement$),
        ('game_item_container_entry_removal_proven()',
$anchor$       AND (m->>'ordinal')::numeric=OLD.placement_ordinal AND r.world_id=OLD.world_id
       AND i.quantity=0 AND i.lifecycle=2 AND i.last_transaction_id=r.transaction_id
$anchor$,
$replacement$       AND (m->>'ordinal')::numeric=OLD.placement_ordinal AND r.world_id=OLD.world_id
       AND NOT m ? 'parent'
       AND i.quantity=0 AND i.lifecycle=2 AND i.last_transaction_id=r.transaction_id
$replacement$),
        ('game_item_nested_entry_proven()',
$anchor$    RAISE EXCEPTION 'nested container custody changes only by an item loop move'$anchor$,
$replacement$    -- 5227: the whole BURN of a stack sold out of this bag, by the trade of this transaction.
    IF TG_OP = 'DELETE' AND EXISTS (
        SELECT 1 FROM game_npc_trade_lines l
          JOIN game_npc_trades t ON t.transaction_id = l.transaction_id
          JOIN game_item_instances i ON i.item_instance_id = l.item_instance_id
         WHERE l.item_instance_id = OLD.item_instance_id
           AND t.side = 2 AND l.line_kind = 3 AND l.quantity_after = 0
           AND l.source_parent_item_instance_id = OLD.parent_item_instance_id
           AND l.placement_ordinal = OLD.placement_ordinal
           AND t.world_id = OLD.world_id
           AND i.last_transaction_id = l.transaction_id AND i.lifecycle = 2 AND i.quantity = 0
           AND l.created_xact_id = pg_current_xact_id()
           AND t.created_xact_id = pg_current_xact_id()
           AND game_item_backpack_bag(t.character_id, t.world_id, OLD.parent_item_instance_id)) THEN
        RETURN NULL;
    END IF;
    -- 5227: an imbuement material spent to zero out of this bag, in this same transaction.
    IF TG_OP = 'DELETE' AND EXISTS (
        SELECT 1 FROM game_item_imbuement_records r
          CROSS JOIN LATERAL jsonb_array_elements(r.materials) m
          JOIN game_item_instances i ON i.item_instance_id = (m->>'item')::uuid
         WHERE i.item_instance_id = OLD.item_instance_id
           AND (m->>'parent')::uuid = OLD.parent_item_instance_id
           AND (m->>'ordinal')::numeric = OLD.placement_ordinal
           AND r.world_id = OLD.world_id
           AND i.last_transaction_id = r.transaction_id AND i.lifecycle = 2 AND i.quantity = 0
           AND r.created_xact_id = pg_current_xact_id()
           AND game_item_backpack_bag(r.character_id, r.world_id, OLD.parent_item_instance_id)) THEN
        RETURN NULL;
    END IF;
    RAISE EXCEPTION 'nested container custody changes only by an item loop move'$replacement$),
        ('game_item_imbuement_admit()',
$anchor$ THEN RAISE EXCEPTION 'duplicate imbuement material' USING ERRCODE='23514'; END IF;
$anchor$,
$replacement$ THEN RAISE EXCEPTION 'duplicate imbuement material' USING ERRCODE='23514'; END IF;
 IF (SELECT count(DISTINCT value->'before'->>'definition_production_key') FROM jsonb_array_elements(NEW.materials))>3
 THEN RAISE EXCEPTION 'an imbuement takes at most three source kinds' USING ERRCODE='23514'; END IF;
$replacement$),
        ('game_item_imbuement_admit()',
$anchor$     OR NOT EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=i.item_instance_id
                     AND e.character_id=NEW.character_id AND e.world_id=NEW.world_id
                     AND e.parent_item_instance_id=NEW.parent_item_instance_id
                     AND e.placement_ordinal=(m->>'ordinal')::numeric)
$anchor$,
$replacement$     OR NOT (CASE WHEN m ? 'parent' THEN
              EXISTS(SELECT 1 FROM game_item_nested_entries e WHERE e.item_instance_id=i.item_instance_id
                     AND e.world_id=NEW.world_id AND e.parent_item_instance_id=(m->>'parent')::uuid
                     AND e.placement_ordinal=(m->>'ordinal')::numeric)
              AND game_item_backpack_bag(NEW.character_id,NEW.world_id,(m->>'parent')::uuid)
              AND NOT EXISTS(SELECT 1 FROM game_item_tiers WHERE item_instance_id=i.item_instance_id)
              AND NOT EXISTS(SELECT 1 FROM game_item_bindings WHERE item_instance_id=i.item_instance_id)
            ELSE EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=i.item_instance_id
                     AND e.character_id=NEW.character_id AND e.world_id=NEW.world_id
                     AND e.parent_item_instance_id=NEW.parent_item_instance_id
                     AND e.placement_ordinal=(m->>'ordinal')::numeric) END)
$replacement$),
        ('game_item_imbuement_complete(uuid)',
$anchor$     OR (i.quantity=0 AND EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id))
     OR (i.quantity>0 AND NOT EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id
          AND character_id=r.character_id AND parent_item_instance_id=r.parent_item_instance_id
          AND placement_ordinal=(m->>'ordinal')::numeric))
$anchor$,
$replacement$     OR (i.quantity=0 AND (EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id)
          OR EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=i.item_instance_id)))
     OR (i.quantity>0 AND NOT (CASE WHEN m ? 'parent' THEN
          EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=i.item_instance_id
          AND world_id=r.world_id AND parent_item_instance_id=(m->>'parent')::uuid
          AND placement_ordinal=(m->>'ordinal')::numeric)
        ELSE EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id
          AND character_id=r.character_id AND parent_item_instance_id=r.parent_item_instance_id
          AND placement_ordinal=(m->>'ordinal')::numeric) END))
     OR (m ? 'parent' AND NOT game_item_backpack_bag(r.character_id,r.world_id,(m->>'parent')::uuid))
$replacement$)
    ) AS c(target, anchor, replacement) LOOP
        body := pg_get_functiondef(change.target::regprocedure);
        CONTINUE WHEN strpos(body, change.replacement) > 0;
        IF (length(body)-length(replace(body,change.anchor,'')))/length(change.anchor) <> 1 THEN
            RAISE EXCEPTION 'Nested item source check changed: % at %', change.target, left(change.anchor, 80);
        END IF;
        -- pg_get_functiondef keeps the installed search path and privileges.
        EXECUTE replace(body, change.anchor, change.replacement);
    END LOOP;
    EXECUTE format('ALTER FUNCTION game_item_backpack_bag(uuid,uuid,uuid) SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $nested_sources$;
REVOKE ALL ON FUNCTION game_item_backpack_bag(UUID,UUID,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_item_backpack_bag(UUID,UUID,UUID) TO oteryn_game_runtime;
