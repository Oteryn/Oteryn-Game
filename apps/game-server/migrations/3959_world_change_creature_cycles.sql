-- Mutable World state for timed creature cohorts, shared by all serving Channels.
CREATE TABLE game_world_change_creature_cycles (
    world_id uuid NOT NULL,
    change_key text NOT NULL CHECK (length(change_key) BETWEEN 1 AND 100),
    reset_epoch numeric(20,0) NOT NULL,
    generation bigint NOT NULL DEFAULT 0 CHECK (generation >= 0),
    started_ms bigint CHECK (started_ms >= 0),
    started_this_epoch boolean NOT NULL DEFAULT false,
    PRIMARY KEY (world_id, change_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_reset_epochs
);
CREATE INDEX game_world_change_creature_cycles_epoch
    ON game_world_change_creature_cycles(world_id, reset_epoch);
REVOKE ALL ON game_world_change_creature_cycles FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_change_creature_cycles TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_creature_cycles TO oteryn_game_control;
