-- Read-only, masked inputs to the Game ADM custody status operation.
-- The agent selects one listing, one asset and at most one hold by exact key.
CREATE VIEW admin_read.bazaar_custody WITH (security_barrier = true) AS
SELECT listing_id, world_id, seller_account_id, 'CHARACTER'::text AS asset_kind,
       character_id AS asset_id, lock_id AS custody_id, revision, state,
       transfer_sale_id AS sale_id, last_operation_id
FROM public.game_bazaar_locks
UNION ALL
SELECT listing_id, world_id, seller_account_id, 'ITEM'::text,
       item_instance_id, escrow_id, revision, state, sale_id, last_operation_id
FROM public.game_bazaar_escrows;

CREATE VIEW admin_read.bazaar_gold_hold WITH (security_barrier = true) AS
SELECT hold_id, listing_id, world_id, seller_account_id, buyer_account_id, sale_id,
       revision, state, delivery_operation_id, encode(delivery_receipt_digest, 'hex') AS delivery_receipt_digest
FROM public.game_bazaar_gold_holds;

-- A local admission is reportable evidence. It cannot establish that Platform
-- has completed resync or that the external restore register has not advanced.
CREATE VIEW admin_read.bazaar_admitted_generation WITH (security_barrier = true) AS
SELECT recovery_generation FROM public.game_character_recovery_admissions
ORDER BY recovery_generation DESC LIMIT 1;

CREATE VIEW admin_read.bazaar_committed_step WITH (security_barrier = true) AS
SELECT d.issuer, d.operation_id, d.world_id, d.command, d.recovery_generation,
       encode(d.receipt_digest, 'hex') AS receipt_digest,
       CASE WHEN d.issuer = 'OTERYN_PLATFORM_BAZAAR_AUTHORITY'
            THEN convert_from(d.intent, 'UTF8')::jsonb ->> 'listing_id' END AS listing_id,
       CASE WHEN d.command = 'TransferCharacterOwnership'
            THEN convert_from(d.intent, 'UTF8')::jsonb ->> 'character_id' END AS character_id,
       CASE WHEN d.command = 'TransferCharacterOwnership'
            THEN convert_from(d.intent, 'UTF8')::jsonb ->> 'purpose' END AS transfer_purpose
FROM public.game_bazaar_decisions AS d
WHERE d.result_code = 'CHAR_CMD_OK'
  AND d.command IN ('BindBazaarCharacterTransfer', 'DeliverBazaarItem', 'EscrowBazaarItem',
                    'LockBazaarCharacter', 'ReturnBazaarItem', 'TransferCharacterOwnership',
                    'UnlockBazaarCharacter');

CREATE VIEW admin_read.bazaar_payout WITH (security_barrier = true) AS
SELECT d.operation_id, d.world_id, d.recovery_generation,
       encode(d.receipt_digest, 'hex') AS receipt_digest,
       convert_from(d.intent, 'UTF8')::jsonb ->> 'listing_id' AS listing_id,
       convert_from(d.intent, 'UTF8')::jsonb ->> 'sale_id' AS sale_id,
       convert_from(d.intent, 'UTF8')::jsonb ->> 'hold_id' AS hold_id,
       convert_from(d.intent, 'UTF8')::jsonb ->> 'delivery_operation_id' AS delivery_operation_id,
       convert_from(d.intent, 'UTF8')::jsonb ->> 'delivery_receipt_digest' AS delivery_receipt_digest
FROM public.game_bazaar_decisions AS d
JOIN public.game_bazaar_gold_burns AS b USING (issuer, operation_id, world_id)
WHERE d.issuer = 'OTERYN_PLATFORM_BAZAAR_AUTHORITY' AND d.command = 'PayoutBazaarGold'
  AND d.result_code = 'CHAR_CMD_OK';

REVOKE ALL ON admin_read.bazaar_custody, admin_read.bazaar_gold_hold,
    admin_read.bazaar_admitted_generation, admin_read.bazaar_committed_step,
    admin_read.bazaar_payout FROM PUBLIC;
GRANT SELECT ON admin_read.bazaar_custody, admin_read.bazaar_gold_hold,
    admin_read.bazaar_admitted_generation, admin_read.bazaar_committed_step,
    admin_read.bazaar_payout TO oteryn_game_admin_read;
