-- A client may retry an analyser reset after losing its reply. The operation id
-- identifies the immutable interval outcome without applying the reset twice.
CREATE TABLE game_party_hunt_reset_receipts (
    party_id uuid NOT NULL REFERENCES game_parties(party_id) ON DELETE CASCADE,
    operation_id uuid NOT NULL,
    hunt_interval bigint NOT NULL CHECK (hunt_interval >= 1),
    elapsed_seconds bigint NOT NULL CHECK (elapsed_seconds >= 0),
    leader_prices jsonb,
    PRIMARY KEY (party_id, operation_id)
);

REVOKE ALL ON TABLE game_party_hunt_reset_receipts FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE game_party_hunt_reset_receipts TO oteryn_game_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE game_party_hunt_reset_receipts TO oteryn_game_control;
