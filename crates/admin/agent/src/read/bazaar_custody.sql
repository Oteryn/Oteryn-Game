SELECT jsonb_build_object(
    'listing_id', c.listing_id,
    'sale_id', COALESCE(c.sale_id, h.sale_id),
    'asset_kind', c.asset_kind,
    'custody_id', c.custody_id,
    'custody_revision', c.revision::text,
    'custody_state', CASE
        WHEN c.state = 'locked' AND step.transfer_purpose = 'BAZAAR_SETTLEMENT' THEN 'DELIVERED'
        WHEN c.state = 'locked' AND step.transfer_purpose = 'BAZAAR_ESCROW_RETURN' THEN 'RETURNED'
        ELSE upper(c.state) END,
    'admitted_generation', g.recovery_generation::text,
    'custody_step', CASE WHEN step.operation_id IS NOT NULL THEN jsonb_build_object(
        'operation_id', step.operation_id, 'command', step.command, 'receipt_digest', step.receipt_digest) END,
    'funding', CASE WHEN h.hold_id IS NOT NULL THEN jsonb_build_object(
        'hold_id', h.hold_id, 'currency', 'GOLD', 'hold_revision', h.revision::text, 'hold_state', h.state,
        'delivery_step', CASE WHEN delivery.operation_id IS NOT NULL THEN jsonb_build_object(
            'operation_id', delivery.operation_id, 'command', delivery.command, 'receipt_digest', delivery.receipt_digest) END,
        'payout_step', CASE WHEN payout.operation_id IS NOT NULL THEN jsonb_build_object(
            'operation_id', payout.operation_id, 'command', 'PayoutBazaarGold', 'receipt_digest', payout.receipt_digest) END) END
)
FROM admin_read.bazaar_custody AS c
LEFT JOIN admin_read.bazaar_admitted_generation AS g ON true
LEFT JOIN admin_read.bazaar_gold_hold AS h
    ON h.hold_id = $6 AND h.buyer_account_id = $7
    AND (h.listing_id, h.seller_account_id, h.world_id) = (c.listing_id, c.seller_account_id, c.world_id)
    AND (c.sale_id IS NULL OR h.sale_id = c.sale_id)
    AND ($8::uuid IS NULL OR h.sale_id = $8)
LEFT JOIN admin_read.bazaar_committed_step AS step
    ON step.operation_id = c.last_operation_id AND step.world_id = c.world_id
    AND step.recovery_generation = g.recovery_generation
    AND ((step.issuer = 'OTERYN_PLATFORM_BAZAAR_AUTHORITY' AND step.listing_id = c.listing_id::text AND
          ((c.asset_kind = 'ITEM' AND step.command IN ('EscrowBazaarItem', 'DeliverBazaarItem', 'ReturnBazaarItem')) OR
           (c.asset_kind = 'CHARACTER' AND step.command IN ('LockBazaarCharacter', 'BindBazaarCharacterTransfer', 'UnlockBazaarCharacter')))) OR
         (step.issuer = 'OTERYN_PLATFORM_CHARACTER_AUTHORITY' AND c.asset_kind = 'CHARACTER'
          AND step.command = 'TransferCharacterOwnership' AND step.character_id = c.asset_id::text))
LEFT JOIN admin_read.bazaar_committed_step AS delivery
    ON delivery.operation_id = h.delivery_operation_id AND delivery.world_id = c.world_id
    AND delivery.receipt_digest = h.delivery_receipt_digest AND delivery.recovery_generation = g.recovery_generation
    AND ((c.asset_kind = 'ITEM' AND delivery.issuer = 'OTERYN_PLATFORM_BAZAAR_AUTHORITY'
          AND delivery.command = 'DeliverBazaarItem' AND delivery.listing_id = c.listing_id::text) OR
         (c.asset_kind = 'CHARACTER' AND delivery.issuer = 'OTERYN_PLATFORM_CHARACTER_AUTHORITY'
          AND delivery.command = 'TransferCharacterOwnership' AND delivery.transfer_purpose = 'BAZAAR_SETTLEMENT'
          AND delivery.character_id = c.asset_id::text))
LEFT JOIN admin_read.bazaar_payout AS payout
    ON payout.operation_id = $9 AND payout.world_id = c.world_id
    AND payout.recovery_generation = g.recovery_generation
    AND (payout.listing_id, payout.sale_id, payout.hold_id) = (c.listing_id::text, h.sale_id::text, h.hold_id::text)
    AND payout.delivery_operation_id = delivery.operation_id::text AND payout.delivery_receipt_digest = delivery.receipt_digest
WHERE c.listing_id = $1 AND c.world_id = $2 AND c.seller_account_id = $3 AND c.asset_kind = $4 AND c.asset_id = $5
    AND ($6::uuid IS NULL OR h.hold_id IS NOT NULL)
    AND ($8::uuid IS NULL OR COALESCE(c.sale_id, h.sale_id) = $8)
LIMIT 2
