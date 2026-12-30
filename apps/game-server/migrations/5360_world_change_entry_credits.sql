-- Personal admissions outlive the World epoch in which they were earned.
CREATE TABLE game_world_change_entry_credits (
    character_id UUID NOT NULL REFERENCES game_character_roots ON DELETE CASCADE,
    world_id UUID NOT NULL,
    change_key TEXT NOT NULL,
    credits BIGINT NOT NULL CHECK (credits >= 0),
    PRIMARY KEY (character_id, world_id, change_key)
);
REVOKE ALL ON game_world_change_entry_credits FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_change_entry_credits TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_entry_credits TO oteryn_game_control;
