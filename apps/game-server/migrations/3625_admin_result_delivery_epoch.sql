-- Pre-epoch rows have no trustworthy delivery owner. Epoch zero marks them
-- for retirement by the next agent without removing their durable receipts.
ALTER TABLE admin_result_delivery
    ADD COLUMN owner_epoch bigint NOT NULL DEFAULT 0 CHECK (owner_epoch >= 0);
ALTER TABLE admin_result_delivery ALTER COLUMN owner_epoch DROP DEFAULT;

DROP INDEX admin_result_delivery_due;
CREATE INDEX admin_result_delivery_due ON admin_result_delivery (agent_id, owner_epoch, retry_at, request_id);
