CREATE TABLE game_character_step_in_reuse (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    reuse_key TEXT NOT NULL CHECK (length(reuse_key) BETWEEN 1 AND 128),
    deadline_second BIGINT NOT NULL CHECK (deadline_second > 0),
    PRIMARY KEY (character_id, reuse_key)
);

REVOKE ALL ON game_character_step_in_reuse FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_character_step_in_reuse TO oteryn_game_runtime;
GRANT SELECT ON game_character_step_in_reuse TO oteryn_game_control;
