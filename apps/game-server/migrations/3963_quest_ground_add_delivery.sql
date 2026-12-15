-- Older receipts have no delivery proof. Keep them immutable and require proof
-- for every new receipt without inventing a recipient session for old moves.
ALTER TABLE game_quest_ground_add_receipts
    ADD COLUMN recipient_session UUID,
    ADD COLUMN recipient_lease_generation NUMERIC(20,0) CHECK (recipient_lease_generation>0),
    ADD COLUMN recipient_actor BYTEA CHECK (octet_length(recipient_actor)=16),
    ADD COLUMN recipient_movement_revision NUMERIC(20,0) CHECK (recipient_movement_revision>=0),
    ADD COLUMN frame_digest BYTEA CHECK (octet_length(frame_digest)=32),
    ADD CONSTRAINT game_quest_ground_add_delivery_check CHECK (
        frame_digest IS NOT NULL AND
        num_nonnulls(recipient,recipient_session,recipient_lease_generation,
                     recipient_actor,recipient_movement_revision) IN (0,5)
    ) NOT VALID;
