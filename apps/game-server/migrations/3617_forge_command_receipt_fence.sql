-- Keep existing rows as duplicate guards. Their original full fence is unavailable.
-- The existing game_forge_operation_immutable trigger covers both new columns.
ALTER TABLE game_forge_operations
    ADD COLUMN replay_fence BYTEA CHECK (octet_length(replay_fence) = 57),
    ADD COLUMN refusal_reason SMALLINT CHECK (refusal_reason BETWEEN 1 AND 21);

-- The reservation commit spends work allowance before the effects transaction.
-- Its command-specific receipt proves that the allowance need not be charged again.
CREATE TABLE game_forge_prepared_commands (
    game_session_id UUID NOT NULL CHECK (game_character_is_uuid_v7(game_session_id)),
    command_id NUMERIC(20,0) NOT NULL CHECK (command_id BETWEEN 1 AND 18446744073709551615),
    character_id UUID NOT NULL,
    occurrence_id UUID NOT NULL,
    replay_fence BYTEA NOT NULL CHECK (octet_length(replay_fence) = 57),
    PRIMARY KEY (game_session_id, command_id),
    FOREIGN KEY (character_id, occurrence_id)
        REFERENCES game_forge_reservations (character_id, occurrence_id)
);
CREATE INDEX game_forge_prepared_commands_occurrence
    ON game_forge_prepared_commands (character_id, occurrence_id);
CREATE TRIGGER game_forge_prepared_commands_immutable
    BEFORE UPDATE OR DELETE ON game_forge_prepared_commands
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_forge_prepared_commands_no_truncate
    BEFORE TRUNCATE ON game_forge_prepared_commands
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();
REVOKE ALL ON game_forge_prepared_commands FROM PUBLIC;
GRANT SELECT, INSERT ON game_forge_prepared_commands TO oteryn_game_runtime;
