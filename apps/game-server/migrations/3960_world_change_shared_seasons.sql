CREATE TABLE game_world_change_seasons (
    world_id UUID NOT NULL,
    season_key TEXT NOT NULL,
    season_year INTEGER NOT NULL,
    progress JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(progress) = 'object'),
    PRIMARY KEY (world_id, season_key, season_year)
);

CREATE TABLE game_world_change_season_participants (
    world_id UUID NOT NULL,
    season_key TEXT NOT NULL,
    season_year INTEGER NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots ON DELETE CASCADE,
    claimed BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (world_id, season_key, season_year, character_id),
    FOREIGN KEY (world_id, season_key, season_year) REFERENCES game_world_change_seasons
);
CREATE INDEX game_world_change_season_participants_by_character
    ON game_world_change_season_participants(character_id);

REVOKE ALL ON game_world_change_seasons, game_world_change_season_participants FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_change_seasons, game_world_change_season_participants TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_seasons, game_world_change_season_participants TO oteryn_game_control;
