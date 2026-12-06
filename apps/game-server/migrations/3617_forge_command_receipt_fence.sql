-- Keep existing rows as duplicate guards. Their original full fence is unavailable.
-- The existing game_forge_operation_immutable trigger covers both new columns.
ALTER TABLE game_forge_operations
    ADD COLUMN replay_fence BYTEA CHECK (octet_length(replay_fence) = 57),
    ADD COLUMN refusal_reason SMALLINT CHECK (refusal_reason BETWEEN 1 AND 21);
