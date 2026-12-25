-- The World owns the hatch clock. The raid owner supplies the placement proof.
CREATE TABLE game_world_change_hatches (
    world_id UUID NOT NULL,
    event_key TEXT NOT NULL CHECK (length(event_key) BETWEEN 1 AND 128),
    season INTEGER NOT NULL CHECK (season > 0),
    reset_epoch NUMERIC(20,0) NOT NULL CHECK (reset_epoch > 0),
    raid_key TEXT NOT NULL CHECK (length(raid_key) BETWEEN 1 AND 160),
    ready_at_ms BIGINT NOT NULL CHECK (ready_at_ms > 0),
    firing_id UUID REFERENCES game_world_raid_firings(firing_id),
    PRIMARY KEY (world_id, event_key, season, reset_epoch, raid_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_reset_epochs(world_id, reset_epoch)
);
CREATE INDEX game_world_change_hatches_reset ON game_world_change_hatches(world_id, reset_epoch);
CREATE INDEX game_world_change_hatches_firing ON game_world_change_hatches(firing_id)
    WHERE firing_id IS NOT NULL;

CREATE TABLE game_world_change_hatch_participants (
    world_id UUID NOT NULL,
    event_key TEXT NOT NULL,
    season INTEGER NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL CHECK (reset_epoch > 0),
    raid_key TEXT NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    PRIMARY KEY (world_id, event_key, season, reset_epoch, raid_key, character_id),
    FOREIGN KEY (world_id, event_key, season, reset_epoch, raid_key)
        REFERENCES game_world_change_hatches
);
CREATE INDEX game_world_change_hatch_participants_character
    ON game_world_change_hatch_participants(character_id, event_key, season);

CREATE TABLE game_world_change_hatch_claims (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    event_key TEXT NOT NULL CHECK (length(event_key) BETWEEN 1 AND 128),
    season INTEGER NOT NULL CHECK (season > 0),
    PRIMARY KEY (character_id, event_key, season)
);
REVOKE ALL ON game_world_change_hatches, game_world_change_hatch_participants,
    game_world_change_hatch_claims FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE (firing_id) ON game_world_change_hatches TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_world_change_hatch_participants,
    game_world_change_hatch_claims TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_hatches, game_world_change_hatch_participants,
    game_world_change_hatch_claims TO oteryn_game_control;
