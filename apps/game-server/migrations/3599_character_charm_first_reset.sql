CREATE TABLE game_character_charm_reset_state (
    character_id uuid PRIMARY KEY REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    first_reset_used boolean NOT NULL CHECK (first_reset_used)
);

REVOKE ALL ON game_character_charm_reset_state FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_charm_reset_state TO oteryn_game_runtime;
GRANT SELECT ON game_character_charm_reset_state TO oteryn_game_control;
