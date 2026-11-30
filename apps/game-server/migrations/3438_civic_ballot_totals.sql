-- One election per world, shared across channels. The quest writer owns the
-- immutable command receipt and updates these totals in that same transaction.
CREATE TABLE game_world_civic_ballot_totals (
    world_id UUID NOT NULL,
    election_key TEXT NOT NULL CHECK (length(election_key) BETWEEN 1 AND 128),
    period BIGINT NOT NULL CHECK (period >= 0),
    topic TEXT NOT NULL CHECK (length(topic) BETWEEN 1 AND 64),
    choice TEXT NOT NULL CHECK (length(choice) BETWEEN 1 AND 64),
    votes BIGINT NOT NULL CHECK (votes > 0),
    PRIMARY KEY (world_id, election_key, period, topic, choice)
);

CREATE UNIQUE INDEX game_rathleton_ballot_command
    ON game_character_quest_receipts (character_id, cause_id, cause_ordinal)
    WHERE cause_kind = 'command'
      AND transition_key LIKE 'oteryn:quest-reward/rathleton/ballot/%';

REVOKE ALL ON game_world_civic_ballot_totals FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_civic_ballot_totals TO oteryn_game_runtime;
GRANT SELECT ON game_world_civic_ballot_totals TO oteryn_game_control;
