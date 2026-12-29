-- An exact departure is counted in the transaction that records its receipt.
CREATE TABLE game_snowbunny_footprints (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    event_id BYTEA NOT NULL CHECK (octet_length(event_id) = 16),
    PRIMARY KEY (character_id, event_id)
);

REVOKE ALL ON game_snowbunny_footprints FROM PUBLIC;
GRANT SELECT, INSERT ON game_snowbunny_footprints TO oteryn_game_runtime;
GRANT SELECT ON game_snowbunny_footprints TO oteryn_game_control;
