-- A login may commit with a newer observation of its signing key that says the same.
-- It searches the newest observation of its own key. The key id comes from the login, so
-- without this index an unknown key would walk the whole history, which is never deleted.
CREATE INDEX game_native_observation_newest_per_key
    ON game_durability_native_source_observation_history
        (registration_id, source_authority, floor_subject, signing_key_id, source_revision DESC)
    WHERE signing_key_id IS NOT NULL;

-- The trust observation that was current when a login committed, if it was newer than the
-- one in the stored operation. No row means that the two were the same. This is not a
-- column of the receipts: an older binary refuses a receipt with a column it does not know.
CREATE TABLE game_durability_fresh_admission_renewed_trust (
    replay_key BYTEA PRIMARY KEY
        REFERENCES game_durability_fresh_admission_receipts (replay_key),
    source_revision NUMERIC(20, 0) NOT NULL
        CHECK (source_revision BETWEEN 1 AND 18446744073709551615),
    decision_identity TEXT NOT NULL CHECK (octet_length(decision_identity) BETWEEN 1 AND 256),
    source_observed_at BIGINT NOT NULL CHECK (source_observed_at >= 0),
    clock_uncertainty_seconds SMALLINT NOT NULL CHECK (clock_uncertainty_seconds BETWEEN 0 AND 5),
    publication_revision NUMERIC(20, 0) NOT NULL
        CHECK (publication_revision BETWEEN 1 AND 18446744073709551615)
);
REVOKE ALL ON game_durability_fresh_admission_renewed_trust FROM PUBLIC;
GRANT SELECT, INSERT ON game_durability_fresh_admission_renewed_trust TO oteryn_game_runtime;
GRANT SELECT ON game_durability_fresh_admission_renewed_trust TO oteryn_game_control;
