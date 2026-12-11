-- Keep the existing per-character List Expansion reservations and retry proofs.
-- A Permanent Prey Slot reservation instead serializes the account on its world.
ALTER TABLE game_prey_expansion_purchases
    ADD COLUMN slot_account_id UUID,
    DROP CONSTRAINT game_prey_expansion_purchases_pkey,
    DROP CONSTRAINT game_prey_expansion_purchases_purchase_id_key,
    ADD PRIMARY KEY (purchase_id);
CREATE UNIQUE INDEX game_prey_list_purchase_character
    ON game_prey_expansion_purchases(character_id) WHERE slot_account_id IS NULL;
CREATE INDEX game_prey_slot_purchase_character
    ON game_prey_expansion_purchases(character_id) WHERE slot_account_id IS NOT NULL;
CREATE UNIQUE INDEX game_prey_slot_purchase_account_world
    ON game_prey_expansion_purchases(slot_account_id, world_id) WHERE slot_account_id IS NOT NULL;

ALTER TABLE game_account_prey_unlocks
    ADD COLUMN store_operation_id UUID UNIQUE REFERENCES store_delivery_receipts(operation_id),
    ADD CONSTRAINT game_prey_store_slot_target CHECK (store_operation_id IS NULL OR target = 3);

ALTER TABLE store_delivery_receipts DROP CONSTRAINT store_delivery_payload_kind;
ALTER TABLE store_delivery_receipts ADD CONSTRAINT store_delivery_payload_kind CHECK (
    (item_instance_id IS NOT NULL AND entitlement_key IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'prey-list-expansion' AND purchase_request_id IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key IN ('charm-expansion', 'permanent-prey-slot') AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key IS NULL AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-cosmetic:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-blessing:%' AND purchase_request_id IS NOT NULL)
);

DROP TRIGGER store_hireling_delivery_proven ON store_delivery_receipts;
CREATE CONSTRAINT TRIGGER store_hireling_delivery_proven
    AFTER INSERT ON store_delivery_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (
        NEW.purchase_request_id IS NOT NULL
        AND NEW.entitlement_key IS DISTINCT FROM 'charm-expansion'
        AND NEW.entitlement_key IS DISTINCT FROM 'permanent-prey-slot'
        AND (NEW.entitlement_key IS NULL OR (
            NEW.entitlement_key NOT LIKE 'store-cosmetic:%'
            AND NEW.entitlement_key NOT LIKE 'store-blessing:%'
        ))
    ) EXECUTE FUNCTION game_store_hireling_delivery_proven();

-- Runtime still has read-only access to the entitlement table. Only the proven
-- Store delivery may write target 3 alongside its fenced Prey receipt and outbox.
CREATE FUNCTION game_store_permanent_prey_slot_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM game_prey_expansion_purchases reservation
        JOIN store_purchase_requests p ON p.purchase_request_id = reservation.purchase_id
        JOIN game_store_purchase_history h USING (purchase_request_id)
        JOIN game_character_roots c ON c.character_id = p.character_id
        JOIN game_character_prey_receipts r ON r.character_id = c.character_id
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
          AND r.occurrence = NEW.operation_id AND r.created_xact_id = pg_current_xact_id()
          AND NOT r.store_expansion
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
DO $$ BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_store_permanent_prey_slot_proven() SET search_path=pg_catalog,%I,pg_temp',
        current_schema()
    );
END $$;
REVOKE ALL ON FUNCTION game_store_permanent_prey_slot_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER store_permanent_prey_slot_proven
    AFTER INSERT ON store_delivery_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.entitlement_key = 'permanent-prey-slot')
    EXECUTE FUNCTION game_store_permanent_prey_slot_proven();
