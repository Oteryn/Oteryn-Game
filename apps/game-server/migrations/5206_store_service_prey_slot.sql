-- 3552 stores the delivery receipt of a Permanent Prey Slot in store_operation_id;
-- 3880 stores a Prey profile operation there and refuses the 3552 shape. On a store
-- with both, the 3552 foreign key also refuses the 3880 owner. Accept each source
-- with its own owner. Both owner tables are append-only.
ALTER TABLE game_account_prey_unlocks
    DROP CONSTRAINT IF EXISTS game_account_prey_unlocks_store_operation_id_fkey,
    DROP CONSTRAINT game_account_prey_unlocks_source_check,
    ADD CONSTRAINT game_account_prey_unlocks_source_check CHECK (
        (source = 'STORE_CLAIM' AND (store_operation_id IS NULL OR target = 3))
        OR (source = 'STORE_DELIVER' AND target = 3 AND store_operation_id IS NOT NULL)
    );
CREATE FUNCTION game_account_prey_unlock_owner_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF (NEW.source='STORE_CLAIM' AND EXISTS (
            SELECT 1 FROM public.store_delivery_receipts WHERE operation_id=NEW.store_operation_id))
        OR (NEW.source='STORE_DELIVER' AND EXISTS (
            SELECT 1 FROM public.game_store_prey_operations WHERE operation_id=NEW.store_operation_id)) THEN
        RETURN NULL;
    END IF;
    RAISE EXCEPTION 'Prey slot unlock requires its Store operation' USING ERRCODE='23514';
END $$;
REVOKE ALL ON FUNCTION game_account_prey_unlock_owner_proof() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_account_prey_unlock_owner_proven
    AFTER INSERT OR UPDATE OF source, store_operation_id ON game_account_prey_unlocks
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.store_operation_id IS NOT NULL)
    EXECUTE FUNCTION game_account_prey_unlock_owner_proof();

-- The Store worker has no gameplay session, so it cannot write the fenced Prey
-- receipt. Its committed decision of this transaction is the proof instead.
CREATE OR REPLACE FUNCTION game_store_permanent_prey_slot_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM game_prey_expansion_purchases reservation
        JOIN store_purchase_requests p ON p.purchase_request_id = reservation.purchase_id
        JOIN game_store_purchase_history h USING (purchase_request_id)
        JOIN game_character_roots c ON c.character_id = p.character_id
        JOIN store_receipt_outbox o ON o.operation_id = NEW.operation_id
        WHERE reservation.purchase_id = NEW.purchase_request_id
          AND reservation.character_id = NEW.character_id
          AND reservation.slot_account_id = NEW.account_id
          AND reservation.world_id = NEW.world_id
          AND p.state = 2 AND p.account_id = NEW.account_id AND p.character_id = NEW.character_id
          AND h.account_id = p.account_id AND h.character_id = p.character_id
          AND h.offer_key = 'store:permanent-prey-slot'
          AND convert_from(p.answer, 'UTF8')::jsonb->>'order_id' = h.order_id::text
          AND game_store_accepted_operation(p.answer) = NEW.operation_id
          AND c.account_id = NEW.account_id AND c.world_id = NEW.world_id
          AND (EXISTS (
                SELECT 1 FROM game_character_prey_receipts r
                WHERE r.character_id = c.character_id AND r.occurrence = NEW.operation_id
                  AND r.created_xact_id = pg_current_xact_id() AND NOT r.store_expansion
            ) OR EXISTS (
                SELECT 1 FROM game_store_service_decisions d
                WHERE d.operation_id = NEW.operation_id AND d.operation_kind = 'DELIVER'
                  AND d.outcome = 'COMMITTED' AND d.offer_key = 'store:permanent-prey-slot'
                  AND d.purchase_request_id = NEW.purchase_request_id
                  AND d.created_xact_id = pg_current_xact_id()
            ))
    ) THEN
        RAISE EXCEPTION 'Permanent Prey slot requires the accepted Store purchase and fenced Prey receipt'
            USING ERRCODE = '23514';
    END IF;

    INSERT INTO game_account_prey_unlocks
        (account_id, world_id, unlock_kind, target, source, claiming_character_id, store_operation_id)
    VALUES (NEW.account_id, NEW.world_id, 'PREY_SLOT_PERMANENT', 3, 'STORE_CLAIM',
            NEW.character_id, NEW.operation_id);
    RETURN NULL;
END $$;
