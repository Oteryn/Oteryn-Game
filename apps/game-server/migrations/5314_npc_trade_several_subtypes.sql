-- One NPC trade may hold several fluid containers or several charged items. The trade row still
-- keeps one fluid or charge state; every item of the trade has it and is an instance of its own.
-- Every ledger, placement, timed-state, bag and conservation proof stays as it is.
ALTER TABLE game_npc_trades DROP CONSTRAINT game_npc_trade_subtype_exclusive,
 ADD CONSTRAINT game_npc_trade_subtype_exclusive
 CHECK (full_charges IS NULL OR (fluid_subtype IS NULL AND (sell_all OR item_units=quantity)));

DO $$
DECLARE body TEXT; anchor TEXT;
BEGIN
 SELECT pg_get_functiondef('game_npc_trade_fluid_guard()'::regprocedure) INTO STRICT body;
 anchor:='(NOT NEW.sell_all AND (NEW.quantity<>1 OR NEW.item_units<>1))';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'missing NPC single container guard';
 END IF;
 body:=replace(body,anchor,'(NOT NEW.sell_all AND NEW.item_units<>NEW.quantity)');
 anchor:=' IF EXISTS(SELECT 1 FROM game_npc_trade_lines l';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'missing NPC fluid line guard';
 END IF;
 -- A stack would hide how many states were bought or sold, so each such line is one item.
 body:=replace(body,anchor,$guard$ IF (NEW.fluid_subtype IS NOT NULL OR NEW.full_charges IS NOT NULL)
   AND EXISTS(SELECT 1 FROM game_npc_trade_lines l
     WHERE l.transaction_id=NEW.transaction_id AND l.line_kind IN (3,4)
       AND NOT (NEW.currency_key IS NOT NULL AND l.line_kind=CASE NEW.side WHEN 1 THEN 3 ELSE 4 END)
       AND (LEAST(l.quantity_before,l.quantity_after)<>0
         OR GREATEST(l.quantity_before,l.quantity_after)<>1)) THEN
  RAISE EXCEPTION 'NPC fluid or charged items must be single instances' USING ERRCODE='23514';
 END IF;
$guard$||anchor);
 EXECUTE body;
END $$;
