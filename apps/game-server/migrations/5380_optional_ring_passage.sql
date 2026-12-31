-- The ring is a voluntary alternative to the existing paid fare. Both sides
-- of the exchange must agree before either row becomes visible.
DO $migration$
DECLARE previous text;
BEGIN
 SELECT pg_get_expr(conbin,conrelid) INTO STRICT previous FROM pg_constraint
 WHERE conrelid='game_item_craft_records'::regclass AND conname='game_item_craft_records_outputs_check';
 ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_records_outputs_check;
 EXECUTE format('ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_records_outputs_check CHECK ((%s) OR (consume_source AND recipe=''oteryn:npc-handoff.dwarven-ring'' AND outputs=''[]''::jsonb AND before_item->>''definition_production_key''=''oteryn:item.tibia.i3097''))',previous);
 SELECT pg_get_expr(conbin,conrelid) INTO STRICT previous FROM pg_constraint
 WHERE conrelid='game_item_craft_records'::regclass AND conname='game_item_craft_event_source_location_check';
 ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_event_source_location_check;
 EXECUTE format('ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_event_source_location_check CHECK ((%s) OR (consume_source AND recipe=''oteryn:npc-handoff.dwarven-ring'' AND before_item->>''definition_production_key''=''oteryn:item.tibia.i3097'' AND jsonb_typeof(event_source_location)=''object'' AND octet_length(event_source_location::text) BETWEEN 2 AND 4096 AND event_source_location ?& ARRAY[''item_instance_id'',''parent_item_instance_id'',''world_id'',''placement_ordinal'',''placed_transaction_id'']))',previous);
END $migration$;

CREATE FUNCTION game_ring_payment_proven() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE receipt game_newhaven_travel_receipts%ROWTYPE;
        debit game_item_craft_records%ROWTYPE;
BEGIN
 IF TG_TABLE_NAME='game_newhaven_travel_receipts' THEN
   receipt:=NEW;
   SELECT * INTO debit FROM game_item_craft_records WHERE game_session_id=NEW.game_session_id
    AND character_id=NEW.character_id AND command_id=NEW.command_id AND recipe='oteryn:npc-handoff.dwarven-ring';
 ELSE
   debit:=NEW;
   SELECT * INTO receipt FROM game_newhaven_travel_receipts WHERE game_session_id=NEW.game_session_id
    AND command_id=NEW.command_id AND character_id=NEW.character_id;
 END IF;
 IF receipt.created_xact_id IS DISTINCT FROM pg_current_xact_id()
    OR receipt.route NOT IN ('oteryn:service.travel.buddel/camp','oteryn:service.travel.buddel/helheim',
                            'oteryn:service.travel.buddel/okolnir','oteryn:service.travel.buddel/tyrsung','oteryn:service.travel.buddel/svargrond')
    OR receipt.postman_discount_applied IS DISTINCT FROM false
 THEN RAISE EXCEPTION 'Ring requires a matching crossing in the same transaction' USING ERRCODE='23514'; END IF;

 IF receipt.fare_gold_units IS DISTINCT FROM 0 OR receipt.base_fare_gold_units IS DISTINCT FROM 0
    OR debit.created_xact_id IS DISTINCT FROM pg_current_xact_id()
    OR debit.character_id IS DISTINCT FROM receipt.character_id
    OR debit.intent IS DISTINCT FROM receipt.request_binding
    OR debit.before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i3097'
    OR NOT debit.consume_source OR debit.outputs IS DISTINCT FROM '[]'::jsonb
 THEN RAISE EXCEPTION 'Free crossing requires one carried ring' USING ERRCODE='23514'; END IF;
 PERFORM game_item_craft_complete(debit.transaction_id);
 RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER game_ring_receipt_payment AFTER INSERT ON game_newhaven_travel_receipts
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
 WHEN (NEW.fare_gold_units=0 AND NEW.route IN ('oteryn:service.travel.buddel/camp','oteryn:service.travel.buddel/helheim',
                            'oteryn:service.travel.buddel/okolnir','oteryn:service.travel.buddel/tyrsung','oteryn:service.travel.buddel/svargrond'))
 EXECUTE FUNCTION game_ring_payment_proven();
CREATE CONSTRAINT TRIGGER game_ring_debit_payment AFTER INSERT ON game_item_craft_records
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.recipe='oteryn:npc-handoff.dwarven-ring')
 EXECUTE FUNCTION game_ring_payment_proven();
DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_ring_payment_proven() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_ring_payment_proven() FROM PUBLIC;
