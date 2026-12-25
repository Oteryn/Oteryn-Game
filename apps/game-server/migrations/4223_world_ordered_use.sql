-- Ordered-use progress becomes world-scoped. Keep the per-channel rows as an
-- immutable archive and carry one deterministic row per world reset forward:
-- the most advanced channel wins (completed steps, then boss defeat, then the
-- earliest opening, then the most defeated guards, then the lowest channel id).
ALTER TABLE game_world_change_ordered_use RENAME TO game_world_change_ordered_use_channels;
REVOKE INSERT, UPDATE, DELETE ON game_world_change_ordered_use_channels FROM oteryn_game_runtime;
CREATE TABLE game_world_change_ordered_use (
    world_id UUID NOT NULL,
    change_key TEXT NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    state JSONB NOT NULL CHECK (jsonb_typeof(state) = 'object' AND octet_length(state::text) <= 1024),
    PRIMARY KEY (world_id, reset_epoch, change_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_reset_epochs
);
INSERT INTO game_world_change_ordered_use (world_id, change_key, reset_epoch, state)
SELECT DISTINCT ON (world_id, reset_epoch, change_key) world_id, change_key, reset_epoch, state
FROM game_world_change_ordered_use_channels
ORDER BY world_id, reset_epoch, change_key,
    (state->>'completed')::INTEGER DESC NULLS LAST,
    (state->>'boss_defeated')::BOOLEAN DESC NULLS LAST,
    (state->>'opened_ms')::NUMERIC ASC NULLS LAST,
    bit_count(((state->>'defeated_guards')::BIGINT)::BIT(64)) DESC NULLS LAST,
    channel_id;

REVOKE ALL ON game_world_change_ordered_use FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_change_ordered_use TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_ordered_use TO oteryn_game_control;
