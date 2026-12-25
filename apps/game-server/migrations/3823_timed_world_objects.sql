CREATE TABLE game_world_timed_objects (
    world_id uuid NOT NULL,
    event_key text NOT NULL,
    starts_at_ms bigint NOT NULL,
    ends_at_ms bigint NOT NULL,
    rewards_until_ms bigint NOT NULL,
    refresh_ms bigint NOT NULL CHECK (refresh_ms > 0),
    deadlines_ms bigint[] NOT NULL CHECK (cardinality(deadlines_ms) BETWEEN 1 AND 32),
    CHECK (starts_at_ms < ends_at_ms AND ends_at_ms < rewards_until_ms),
    PRIMARY KEY (world_id, event_key, starts_at_ms)
);

CREATE TABLE game_world_timed_object_participants (
    world_id uuid NOT NULL,
    event_key text NOT NULL,
    starts_at_ms bigint NOT NULL,
    character_id uuid NOT NULL,
    permit_until_ms bigint NOT NULL,
    contributions bigint NOT NULL DEFAULT 0 CHECK (contributions BETWEEN 0 AND 4294967295),
    PRIMARY KEY (world_id, event_key, starts_at_ms, character_id),
    FOREIGN KEY (world_id, event_key, starts_at_ms)
        REFERENCES game_world_timed_objects (world_id, event_key, starts_at_ms),
    FOREIGN KEY (character_id) REFERENCES game_character_roots (character_id) ON DELETE CASCADE
);
CREATE INDEX game_world_timed_object_participants_character
    ON game_world_timed_object_participants (character_id);

REVOKE ALL ON game_world_timed_objects, game_world_timed_object_participants FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_timed_objects, game_world_timed_object_participants TO oteryn_game_runtime;
GRANT SELECT ON game_world_timed_objects, game_world_timed_object_participants TO oteryn_game_control;
