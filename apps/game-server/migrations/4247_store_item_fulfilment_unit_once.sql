-- Keep the duplicate check and index build under the same table lock.
LOCK TABLE store_delivery_receipts IN SHARE MODE;

DO $$
BEGIN
    IF EXISTS (
        SELECT 1
          FROM store_delivery_receipts
         WHERE item_instance_id IS NOT NULL
         GROUP BY account_id, character_id, world_id, fulfilment_unit_id
        HAVING count(*) > 1
         LIMIT 1
    ) THEN
        RAISE EXCEPTION 'duplicate item-bearing Store delivery receipts for the same account, character, world and fulfilment unit'
            USING ERRCODE = '23505',
                  HINT = 'Reconcile the existing receipts before applying migration 4247.';
    END IF;
END;
$$;

CREATE UNIQUE INDEX IF NOT EXISTS store_delivery_item_unit_once
    ON store_delivery_receipts (account_id, character_id, world_id, fulfilment_unit_id)
    WHERE item_instance_id IS NOT NULL;
