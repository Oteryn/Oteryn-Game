CREATE TABLE game_world_event_rounds (
    world_id UUID NOT NULL,
    event_key TEXT NOT NULL CHECK (length(event_key) BETWEEN 1 AND 128),
    starts_at BIGINT NOT NULL,
    round_index SMALLINT NOT NULL CHECK (round_index BETWEEN 0 AND 365),
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (world_id, event_key, starts_at, round_index)
);
REVOKE ALL ON game_world_event_rounds FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE (quantity) ON game_world_event_rounds TO oteryn_game_runtime;
GRANT SELECT ON game_world_event_rounds TO oteryn_game_control;
