-- Count the Platform sends of each coin operation. The worker commits the
-- increment before every send, so a terminal refusal can tell whether it answers
-- the first send (attempts = 1) or a retry whose earlier send may have committed.
-- Existing rows start at 0: a refusal of them never releases a held fee.
ALTER TABLE game_coin_operations
    ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0);
