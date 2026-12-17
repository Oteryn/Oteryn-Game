CREATE TABLE game_fishing_shimmer_cooldowns (
    character_id UUID PRIMARY KEY REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    available_at TIMESTAMPTZ NOT NULL
);
REVOKE ALL ON game_fishing_shimmer_cooldowns FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_fishing_shimmer_cooldowns TO oteryn_game_runtime;
GRANT SELECT ON game_fishing_shimmer_cooldowns TO oteryn_game_control;
