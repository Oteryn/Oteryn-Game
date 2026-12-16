-- Keep the channel history intact. Refuse to choose between conflicting
-- states for the same world reset without an explicit reconciliation.
ALTER TABLE game_world_change_ordered_use RENAME TO game_world_change_ordered_use_channels;
CREATE TABLE game_world_change_ordered_use (
    world_id UUID NOT NULL,
    change_key TEXT NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    state JSONB NOT NULL CHECK (jsonb_typeof(state) = 'object' AND octet_length(state::text) <= 1024),
    PRIMARY KEY (world_id, reset_epoch, change_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_reset_epochs
);
INSERT INTO game_world_change_ordered_use (world_id, change_key, reset_epoch, state)
SELECT DISTINCT world_id, change_key, reset_epoch, state FROM game_world_change_ordered_use_channels;
