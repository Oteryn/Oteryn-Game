CREATE TABLE game_event_minigame_scores (
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    world_id uuid NOT NULL,
    event_key text NOT NULL CHECK (length(event_key) BETWEEN 1 AND 64),
    season_start date NOT NULL,
    score jsonb NOT NULL CHECK (jsonb_typeof(score) = 'object' AND octet_length(score::text) <= 24576),
    PRIMARY KEY (character_id, world_id, event_key, season_start)
);

REVOKE ALL ON game_event_minigame_scores FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_event_minigame_scores TO oteryn_game_runtime;
GRANT SELECT ON game_event_minigame_scores TO oteryn_game_control;
