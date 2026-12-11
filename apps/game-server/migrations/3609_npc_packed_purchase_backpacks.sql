-- Keep the first container identity and retain the price of historical one-bag receipts.
ALTER TABLE game_npc_trades
 ADD COLUMN shopping_bag_count SMALLINT CHECK (shopping_bag_count IS NULL OR
   (shopping_bag_item_id IS NOT NULL AND shopping_bag_count BETWEEN 1 AND 2)),
 DROP CONSTRAINT game_npc_trades_line_count_check,
 ADD CONSTRAINT game_npc_trades_line_count_check CHECK (line_count BETWEEN 1 AND
   CASE WHEN shopping_bag_count IS NOT NULL THEN 62 ELSE 42 END),
 DROP CONSTRAINT game_npc_trade_price_with_packaging,
 ADD CONSTRAINT game_npc_trade_price_with_packaging CHECK (
   total_gold_units = unit_price * quantity + CASE WHEN shopping_bag_item_id IS NULL THEN 0
     ELSE 20 * coalesce(shopping_bag_count, 1) END
 );

-- Packed lines reserve 40 bought stacks, 20 coin burns and 2 change mints.
-- The parent trade and consistency guard cap the count of ordinary trade lines.
ALTER TABLE game_npc_trade_lines
 DROP CONSTRAINT game_npc_trade_lines_line_ordinal_check,
 ADD CONSTRAINT game_npc_trade_lines_line_ordinal_check CHECK (line_ordinal BETWEEN 1 AND 62);

-- A paid container occupies one of the consecutive direct slots starting at the first item MINT.
CREATE FUNCTION game_npc_packed_purchase_bags(p_transaction UUID)
RETURNS TABLE (item_instance_id UUID, slot NUMERIC) LANGUAGE SQL VOLATILE AS $bags$
 SELECT bag.item_instance_id, e.placement_ordinal - a.first_ordinal
 FROM game_npc_trades t
 JOIN game_item_container_entries e ON e.parent_item_instance_id=t.backpack_item_instance_id
 JOIN game_item_instances bag ON bag.item_instance_id=e.item_instance_id
 CROSS JOIN LATERAL (
   SELECT min(l.placement_ordinal) AS first_ordinal
   FROM game_npc_trade_lines l WHERE l.transaction_id=t.transaction_id AND l.line_kind=4
 ) a
 WHERE t.transaction_id=p_transaction AND t.created_xact_id=pg_current_xact_id()
   AND t.side=1 AND t.house_key IS NULL AND t.shopping_bag_item_id IS NOT NULL
   AND bag.minted_transaction_id=t.transaction_id AND bag.world_id=t.world_id
   AND bag.definition_family='Item' AND bag.definition_production_key='oteryn:item.tibia.i21411'
   AND bag.quantity=1 AND bag.lifecycle=1 AND bag.last_transaction_id IS NULL
   AND e.character_id=t.character_id AND e.world_id=t.world_id
   AND e.placed_transaction_id=t.transaction_id
   AND e.placement_ordinal >= a.first_ordinal
   AND e.placement_ordinal < a.first_ordinal + coalesce(t.shopping_bag_count,1)
   AND (e.placement_ordinal <> a.first_ordinal OR bag.item_instance_id=t.shopping_bag_item_id)
$bags$;

CREATE OR REPLACE FUNCTION game_npc_packed_purchase_current(p_transaction UUID) RETURNS BOOLEAN
LANGUAGE SQL VOLATILE AS $proof$
 WITH bags AS MATERIALIZED (SELECT * FROM game_npc_packed_purchase_bags(p_transaction)),
      mints AS MATERIALIZED (
        SELECT item_instance_id, placement_ordinal FROM game_npc_trade_lines
        WHERE transaction_id=p_transaction AND line_kind=4
      ),
      shape AS (
        SELECT count(*) AS stacks, min(placement_ordinal) AS first_ordinal FROM mints
      )
 SELECT EXISTS (
   SELECT 1 FROM game_npc_trades t CROSS JOIN shape a
   WHERE t.transaction_id=p_transaction AND t.created_xact_id=pg_current_xact_id()
     AND t.shopping_bag_item_id IS NOT NULL AND a.stacks > 0
     AND coalesce(t.shopping_bag_count,1)=(a.stacks+19)/20
     AND (SELECT count(*) FROM bags)=coalesce(t.shopping_bag_count,1)
     AND (SELECT count(*) FROM game_item_container_entries b
          WHERE b.parent_item_instance_id=t.backpack_item_instance_id)<=20
     AND game_item_loop_tree_size(t.character_id)<=500
     AND (SELECT count(*) FROM bags b JOIN game_item_nested_entries n
          ON n.parent_item_instance_id=b.item_instance_id)=a.stacks
     AND NOT EXISTS (
       SELECT 1 FROM mints l WHERE NOT EXISTS (
         SELECT 1 FROM bags b JOIN game_item_nested_entries n ON n.parent_item_instance_id=b.item_instance_id
         WHERE n.item_instance_id=l.item_instance_id AND n.world_id=t.world_id
           AND n.placed_transaction_id=t.transaction_id
           AND b.slot=div(l.placement_ordinal-a.first_ordinal,20)
           AND n.placement_ordinal=mod(l.placement_ordinal-a.first_ordinal,20)+1
       )
     )
 )
$proof$;

-- Extend the existing guard chain. The normal coin, item line, audit and bank proofs still run.
DO $migration$
DECLARE head RECORD; body TEXT; packed_limit TEXT;
BEGIN
 SELECT pg_get_constraintdef(oid) INTO STRICT body FROM pg_constraint
 WHERE conrelid='game_npc_trades'::regclass AND conname='game_npc_trades_conservation';
 packed_limit := replace(body, 'THEN 42', 'THEN CASE WHEN shopping_bag_count IS NOT NULL THEN 62 ELSE 42 END');
 IF body = packed_limit THEN
   RAISE EXCEPTION 'missing bulk purchase conservation limit';
 END IF;
 ALTER TABLE game_npc_trades DROP CONSTRAINT game_npc_trades_conservation;
 EXECUTE 'ALTER TABLE game_npc_trades ADD CONSTRAINT game_npc_trades_conservation ' || packed_limit;
 EXECUTE format('ALTER FUNCTION game_npc_packed_purchase_bags(uuid) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_npc_packed_purchase_current(uuid) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 FOR head IN SELECT * FROM (VALUES
   ('game_item_mint_consistency_guard',
    't.shopping_bag_item_id=NEW.item_instance_id',
    'EXISTS(SELECT 1 FROM game_npc_packed_purchase_bags(t.transaction_id) b WHERE b.item_instance_id=NEW.item_instance_id)'),
   ('game_item_nested_entry_proven',
    't.shopping_bag_item_id=NEW.parent_item_instance_id',
    'EXISTS(SELECT 1 FROM game_npc_packed_purchase_bags(t.transaction_id) b WHERE b.item_instance_id=NEW.parent_item_instance_id)'),
   ('game_item_placement_proven',
    't.shopping_bag_item_id=NEW.item_instance_id',
    'EXISTS(SELECT 1 FROM game_npc_packed_purchase_bags(t.transaction_id) b WHERE b.item_instance_id=NEW.item_instance_id)'),
   ('game_npc_trade_consistency_guard',
    'AND i.item_instance_id IS DISTINCT FROM NEW.shopping_bag_item_id',
    'AND (NEW.shopping_bag_item_id IS NULL OR NOT EXISTS(
      SELECT 1 FROM game_npc_packed_purchase_bags(NEW.transaction_id) b WHERE b.item_instance_id=i.item_instance_id))'),
   ('game_npc_trade_consistency_guard',
    'item_kind_lines NOT BETWEEN 1 AND 20',
    'item_kind_lines NOT BETWEEN 1 AND CASE WHEN NEW.shopping_bag_count IS NOT NULL THEN 40 ELSE 20 END')
 ) AS replacements(function_name, needle, replacement) LOOP
   SELECT pg_get_functiondef(format('%I()',head.function_name)::regprocedure) INTO STRICT body;
   IF position(head.needle IN body)=0 THEN
     RAISE EXCEPTION 'missing packed purchase guard expression in %',head.function_name;
   END IF;
   EXECUTE replace(body,head.needle,head.replacement);
 END LOOP;
END $migration$;

REVOKE ALL ON FUNCTION game_npc_packed_purchase_bags(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_npc_packed_purchase_bags(UUID) TO oteryn_game_runtime;
