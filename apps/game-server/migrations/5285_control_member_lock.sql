-- The operator tools connect as members of the control role with the database settings of the
-- node, each on a holder slot of its own. With the member lock such a process raises the epoch
-- of its slot like a node does (5270), and with several write connections each of them takes a
-- number. The control role could only read the epochs, so the tools could not start.
-- Rollback: a new migration that revokes the three privileges.
GRANT INSERT, UPDATE ON game_writer_slot_epochs TO oteryn_game_control;
GRANT USAGE ON SEQUENCE game_writer_connection_number TO oteryn_game_control;
