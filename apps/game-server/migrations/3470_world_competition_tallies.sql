CREATE TABLE game_world_competition_tallies (
    world_id uuid NOT NULL,
    competition_key text NOT NULL CHECK (length(competition_key) BETWEEN 1 AND 128),
    opens_at_ms bigint NOT NULL CHECK (opens_at_ms > 0),
    entrant smallint NOT NULL CHECK (entrant BETWEEN 1 AND 16),
    votes bigint NOT NULL CHECK (votes > 0),
    PRIMARY KEY (world_id, competition_key, opens_at_ms, entrant)
);
REVOKE ALL ON game_world_competition_tallies FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_competition_tallies TO oteryn_game_runtime;
GRANT SELECT ON game_world_competition_tallies TO oteryn_game_control;
