CREATE TABLE game_world_change_ordered_use (
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    change_key TEXT NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    state JSONB NOT NULL CHECK (jsonb_typeof(state) = 'object' AND octet_length(state::text) <= 1024),
    PRIMARY KEY (world_id, channel_id, change_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_reset_epochs
);
CREATE INDEX game_world_change_ordered_use_epoch
    ON game_world_change_ordered_use (world_id, reset_epoch);

CREATE TABLE game_world_change_use_cooldowns (
    world_id UUID NOT NULL,
    change_key TEXT NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots ON DELETE CASCADE,
    step SMALLINT NOT NULL CHECK (step BETWEEN 0 AND 254),
    retry_at_ms BIGINT NOT NULL CHECK (retry_at_ms >= 0),
    PRIMARY KEY (world_id, change_key, character_id, step)
);
CREATE INDEX game_world_change_use_cooldowns_character
    ON game_world_change_use_cooldowns (character_id);

CREATE TABLE game_world_change_use_receipts (
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    change_key TEXT NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    game_session_id UUID NOT NULL,
    command_id NUMERIC(20,0) NOT NULL,
    step SMALLINT NOT NULL CHECK (step BETWEEN 0 AND 254),
    outcome JSONB NOT NULL,
    PRIMARY KEY (game_session_id, command_id),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_reset_epochs
);
CREATE INDEX game_world_change_use_receipts_epoch
    ON game_world_change_use_receipts (world_id, reset_epoch);
CREATE TRIGGER game_world_change_use_receipts_immutable BEFORE UPDATE OR DELETE
    ON game_world_change_use_receipts FOR EACH ROW EXECUTE FUNCTION game_world_reset_history_immutable();

REVOKE ALL ON game_world_change_ordered_use, game_world_change_use_cooldowns, game_world_change_use_receipts FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_change_ordered_use, game_world_change_use_cooldowns TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_world_change_use_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_ordered_use, game_world_change_use_cooldowns, game_world_change_use_receipts TO oteryn_game_control;
