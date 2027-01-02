-- Unspent credit only. Quest receipts own gains and the Activity handoff owns
-- the spend. Both are written under their existing Character generation fences.
CREATE TABLE IF NOT EXISTS game_character_rotten_charges (
    character_id UUID NOT NULL,
    creature TEXT NOT NULL CHECK (creature <> ''),
    balance SMALLINT NOT NULL CHECK (balance > 0),
    credit_revision NUMERIC(20,0) NOT NULL,
    PRIMARY KEY (character_id, creature),
    FOREIGN KEY (character_id, credit_revision)
        REFERENCES game_character_quest_receipts(character_id, committed_character_revision)
);
REVOKE ALL ON game_character_rotten_charges FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE, DELETE ON game_character_rotten_charges TO oteryn_game_runtime;
