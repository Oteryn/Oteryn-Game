-- Existing operations guard duplicate IDs but carry no original receipt fence.
-- Wire conversions from Stash and Depot Search retain the original identity.
ALTER TABLE game_character_stash_operations
 ADD COLUMN original_fence BYTEA CHECK(octet_length(original_fence)=57),
 ADD COLUMN command_type BIGINT,
 ADD COLUMN wire_intent BYTEA,
 ADD CHECK((command_type IS NULL)=(wire_intent IS NULL)),
 ADD CHECK(command_type IS NULL OR
   (command_type IN (79,182) AND original_fence IS NOT NULL AND octet_length(wire_intent) BETWEEN 1 AND 460));

-- Depot and Inbox retrievals share this ledger with internal mail and Store claims.
ALTER TABLE game_depot_search_retrieve_receipts
 ADD COLUMN original_fence BYTEA CHECK(octet_length(original_fence)=57),
 ADD COLUMN wire_intent BYTEA CHECK(octet_length(wire_intent) BETWEEN 1 AND 460),
 ADD CHECK((original_fence IS NULL)=(wire_intent IS NULL));
