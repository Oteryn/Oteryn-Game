-- A retried movement cannot spend another credit after its arrival is consumed.
CREATE TABLE game_world_change_entry_receipts (
    character_id UUID NOT NULL REFERENCES game_character_roots ON DELETE CASCADE,
    occurrence_id UUID NOT NULL,
    PRIMARY KEY (character_id, occurrence_id)
);
REVOKE ALL ON game_world_change_entry_receipts FROM PUBLIC;
GRANT SELECT, INSERT ON game_world_change_entry_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_entry_receipts TO oteryn_game_control;
