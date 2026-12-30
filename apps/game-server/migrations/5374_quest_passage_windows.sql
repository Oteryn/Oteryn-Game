CREATE TABLE game_quest_passage_windows (
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    transition_key text NOT NULL CHECK (transition_key <> ''),
    opened_ms bigint NOT NULL CHECK (opened_ms > 0),
    expires_ms bigint NOT NULL CHECK (expires_ms > opened_ms),
    PRIMARY KEY (world_id, channel_id, transition_key)
);
REVOKE ALL ON game_quest_passage_windows FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_quest_passage_windows TO oteryn_game_runtime;
GRANT SELECT ON game_quest_passage_windows TO oteryn_game_control;
