-- Self-only, monotonic guide acknowledgements. Unlocked articles are projected
-- from the current session, not copied from the client or stored as entitlements.
CREATE TABLE game_character_guide_progress (
    character_id UUID PRIMARY KEY REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    read_mask INTEGER NOT NULL CHECK (read_mask BETWEEN 1 AND 4095)
);
REVOKE ALL ON game_character_guide_progress FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE(read_mask) ON game_character_guide_progress TO oteryn_game_runtime;
