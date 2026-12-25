-- A node with several write connections needs more than the lock of its holder slot: when only
-- the connection with that lock is lost, the others can still write while a new owner starts.
-- Every connection of a node therefore holds a second, shared lock of the slot, and a new owner
-- has to get that lock alone before it raises the epoch. A connection of the old process that
-- comes back later reads a higher epoch than its own and is closed.
CREATE TABLE game_writer_slot_epochs (
    slot INTEGER PRIMARY KEY,
    epoch BIGINT NOT NULL CHECK (epoch > 0)
);

-- Each write connection holds a lock with a number of its own. That lock is free again only when
-- the server process of the connection has ended, and with it a COMMIT without an answer. A
-- number is never used twice: a new connection with an old number would look like the lost one.
CREATE SEQUENCE game_writer_connection_number AS INTEGER MINVALUE 1 NO CYCLE;

REVOKE ALL ON game_writer_slot_epochs FROM PUBLIC;
REVOKE ALL ON SEQUENCE game_writer_connection_number FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_writer_slot_epochs TO oteryn_game_runtime;
GRANT USAGE ON SEQUENCE game_writer_connection_number TO oteryn_game_runtime;
GRANT SELECT ON game_writer_slot_epochs TO oteryn_game_control;
