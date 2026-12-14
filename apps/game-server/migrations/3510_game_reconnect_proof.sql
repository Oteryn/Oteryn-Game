-- One current proof per durable GameSession. Existing rows have no proof.
ALTER TABLE game_durability_reconnect_sessions
    ADD COLUMN reconnect_proof_hash BYTEA,
    ADD COLUMN reconnect_proof_expires_at BIGINT,
    ADD COLUMN reconnect_proof_channel_id UUID,
    ADD COLUMN reconnect_proof_generation NUMERIC(20, 0),
    ADD CONSTRAINT game_reconnect_proof_binding CHECK (
        (reconnect_proof_hash IS NULL AND reconnect_proof_expires_at IS NULL
            AND reconnect_proof_channel_id IS NULL AND reconnect_proof_generation IS NULL)
        OR (reconnect_proof_hash IS NOT NULL AND octet_length(reconnect_proof_hash) = 32
            AND reconnect_proof_expires_at IS NOT NULL AND reconnect_proof_expires_at > 0
            AND reconnect_proof_channel_id IS NOT NULL
            AND reconnect_proof_generation IS NOT NULL
            AND reconnect_proof_generation BETWEEN 1 AND current_generation)
    );
