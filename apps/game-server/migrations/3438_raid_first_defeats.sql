CREATE TABLE game_world_raid_first_defeats (
    world_id UUID NOT NULL,
    raid_key TEXT NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL CHECK (reset_epoch BETWEEN 0 AND 18446744073709551615),
    firing_id UUID NOT NULL UNIQUE REFERENCES game_world_raid_firings(firing_id) ON DELETE RESTRICT,
    PRIMARY KEY (world_id, raid_key)
);

REVOKE ALL ON game_world_raid_first_defeats FROM PUBLIC;
GRANT SELECT, INSERT ON game_world_raid_first_defeats TO oteryn_game_runtime;
GRANT SELECT ON game_world_raid_first_defeats TO oteryn_game_control;
