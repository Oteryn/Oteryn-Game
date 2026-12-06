-- Existing operations guard duplicate IDs but carry no original receipt fence.
-- Other owners sharing this ledger leave the command-79 wire identity NULL.
ALTER TABLE game_character_stash_operations
 ADD COLUMN original_fence BYTEA CHECK(octet_length(original_fence)=57),
 ADD COLUMN command_type BIGINT,
 ADD COLUMN wire_intent BYTEA,
 ADD CHECK((command_type IS NULL)=(wire_intent IS NULL)),
 ADD CHECK(command_type IS NULL OR
   (command_type=79 AND original_fence IS NOT NULL AND octet_length(wire_intent) BETWEEN 1 AND 460));
