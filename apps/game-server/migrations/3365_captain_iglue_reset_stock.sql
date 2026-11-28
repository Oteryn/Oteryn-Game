-- A historical collection took both entries. Associate it with the last
-- activated reset at collection time so a subsequent reset replenishes it.
ALTER TABLE game_captain_iglue_chest_stock
    ADD COLUMN reset_epoch NUMERIC(20,0) NOT NULL DEFAULT 0,
    ADD COLUMN letter_available BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN salmon_available BOOLEAN NOT NULL DEFAULT FALSE;

UPDATE game_captain_iglue_chest_stock s
SET reset_epoch = COALESCE((
    SELECT max(e.reset_epoch) FROM game_world_reset_epochs e
    WHERE e.world_id = s.world_id AND e.activated_at <= to_timestamp(s.collected_at)
), 0);
