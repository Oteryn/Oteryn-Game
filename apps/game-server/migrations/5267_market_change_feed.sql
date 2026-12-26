-- Every change of a Market offer that a player can see commits together with one settlement
-- (0191). Each Channel keeps the open offers and the trades of its World in memory and asks once
-- per second which settlements were written since its last look; this index answers that without
-- a scan. Rows are never updated or deleted, so it only grows with them.
CREATE INDEX IF NOT EXISTS t5267_market_settlement_change
    ON game_market_settlements(world_id, created_xact_id, transaction_id);
