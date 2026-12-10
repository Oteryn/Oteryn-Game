-- A settlement checks all its lines. Deferred row guards also check the
-- settlement invariants, but only recheck custody for the item that fired them.
CREATE FUNCTION game_market_complete(t UUID, p_item UUID) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
 r game_market_settlements%ROWTYPE;
 l game_market_item_lines%ROWTYPE;
 i game_item_instances%ROWTYPE;
 n game_item_instances%ROWTYPE;
BEGIN
 SELECT * INTO STRICT r FROM game_market_settlements WHERE transaction_id=t;
 IF r.created_xact_id<>pg_current_xact_id()
  OR COALESCE((SELECT sum(balance_after-balance_before) FROM game_account_bank_entries WHERE market_transaction_id=t),0)+r.escrow_delta+r.held_delta+r.fee<>0
  OR NOT EXISTS(SELECT 1 FROM game_market_operations WHERE transaction_id=t AND world_id=r.world_id)
  OR NOT EXISTS(SELECT 1 FROM game_market_event_outbox WHERE transaction_id=t
       AND payload=to_jsonb(r)-'created_xact_id' AND payload_sha256=sha256(convert_to(payload::text,'UTF8'))
       AND occurred_at_us=r.occurred_at_us)
  OR (SELECT count(*) FROM game_market_value_lines WHERE transaction_id=t)>3
  OR (SELECT count(*) FROM game_account_bank_entries WHERE market_transaction_id=t)<>(SELECT count(*) FROM game_market_value_lines WHERE transaction_id=t)
  OR EXISTS(SELECT 1 FROM game_market_value_lines v LEFT JOIN game_account_bank_entries e USING(entry_id)
       WHERE v.transaction_id=t AND (e.entry_id IS NULL OR v.created_xact_id<>pg_current_xact_id() OR v.entry IS DISTINCT FROM to_jsonb(e)-'created_xact_id'))
  OR (SELECT count(*) FROM game_market_item_lines WHERE transaction_id=t)>100
  OR COALESCE((SELECT sum(moved) FROM game_market_item_lines WHERE transaction_id=t),0)<>r.moved_units THEN
  RAISE EXCEPTION 'Market conservation/receipt/event mismatch' USING ERRCODE='23514';
 END IF;
 FOR l IN SELECT * FROM game_market_item_lines WHERE transaction_id=t
          AND (p_item IS NULL OR source_item=p_item OR output_item=p_item)
          ORDER BY source_item LIMIT 100 LOOP
  SELECT * INTO STRICT i FROM game_item_instances WHERE item_instance_id=l.source_item;
  IF i.last_transaction_id IS DISTINCT FROM t OR i.lifecycle<>1
    OR (to_jsonb(i)-ARRAY['quantity','last_transaction_id']) IS DISTINCT FROM (l.before_item-ARRAY['quantity','last_transaction_id'])
    OR i.quantity<>((l.before_item->>'quantity')::bigint-(CASE WHEN l.source_item=l.output_item THEN 0 ELSE l.moved END)) THEN
   RAISE EXCEPTION 'Market source state or units mismatch' USING ERRCODE='23514'; END IF;
  SELECT * INTO STRICT n FROM game_item_instances WHERE item_instance_id=l.output_item;
  IF n.quantity<>l.moved OR n.lifecycle<>1 OR n.world_id<>r.world_id
    OR (n.definition_family,n.definition_production_key,n.definition_revision_ref) IS DISTINCT FROM
       (i.definition_family,i.definition_production_key,i.definition_revision_ref)
    OR (l.source_item<>l.output_item AND (n.minted_transaction_id<>t OR n.last_transaction_id IS NOT NULL OR n.state_revision<>1))
    OR (l.destination_offer IS NOT NULL AND NOT EXISTS(SELECT 1 FROM game_item_market_escrow_locations WHERE item_instance_id=l.output_item AND offer_id=l.destination_offer AND world_id=r.world_id))
    OR (l.destination_character IS NOT NULL AND NOT EXISTS(SELECT 1 FROM game_item_character_inbox_locations WHERE item_instance_id=l.output_item AND character_id=l.destination_character AND world_id=r.world_id)) THEN
   RAISE EXCEPTION 'Market output/custody mismatch' USING ERRCODE='23514'; END IF;
  IF l.source_item<>l.output_item THEN
   IF l.source_location ? 'offer_id' THEN
    IF NOT EXISTS(SELECT 1 FROM game_item_market_escrow_locations WHERE item_instance_id=l.source_item AND to_jsonb(game_item_market_escrow_locations)=l.source_location) THEN
     RAISE EXCEPTION 'Market split source moved' USING ERRCODE='23514'; END IF;
   ELSE
    IF NOT EXISTS(SELECT 1 FROM game_item_character_depot_locations WHERE item_instance_id=l.source_item AND to_jsonb(game_item_character_depot_locations)=l.source_location) THEN
     RAISE EXCEPTION 'Market split source moved' USING ERRCODE='23514'; END IF;
   END IF;
  END IF;
  PERFORM game_item_location_exclusive(l.source_item);
  PERFORM game_item_location_exclusive(l.output_item);
 END LOOP;
END $$;

CREATE OR REPLACE FUNCTION game_market_complete(t UUID) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
 PERFORM game_market_complete(t, NULL::UUID);
END $$;

CREATE OR REPLACE FUNCTION game_market_consistent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_TABLE_NAME='game_market_item_lines' THEN
  PERFORM game_market_complete(NEW.transaction_id, NEW.source_item);
 ELSE
  PERFORM game_market_complete(NEW.transaction_id);
 END IF;
 RETURN NULL;
END $$;

DO $migration$
DECLARE
 guard RECORD;
 body TEXT;
 full_proof TEXT;
 scoped_proof TEXT;
BEGIN
 EXECUTE format('ALTER FUNCTION game_market_complete(UUID,UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_market_complete(UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_market_consistent() SET search_path=pg_catalog,%I,pg_temp',current_schema());
 FOR guard IN SELECT * FROM (VALUES
  ('game_item_instance_change_proven()', 'last_transaction_id'),
  ('game_item_mint_consistency_guard()', 'minted_transaction_id')
 ) AS guards(signature, transaction_column) LOOP
  body:=pg_get_functiondef(guard.signature::regprocedure);
  full_proof:=format('PERFORM game_market_complete(NEW.%I);',guard.transaction_column);
  scoped_proof:=format('PERFORM game_market_complete(NEW.%I, NEW.item_instance_id);',guard.transaction_column);
  IF strpos(body,full_proof)=0 THEN
   RAISE EXCEPTION 'missing Market proof in %',guard.signature;
  END IF;
  EXECUTE replace(body,full_proof,scoped_proof);
 END LOOP;
END $migration$;

REVOKE ALL ON FUNCTION game_market_complete(UUID,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_market_complete(UUID,UUID) TO oteryn_game_runtime;
