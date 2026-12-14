-- A later fenced controller can resume the original confirmation. Legacy
-- reservations have no recorded controller and can be resumed by the current one.
ALTER TABLE game_store_character_service_reservations
    ADD COLUMN origin_session_id UUID,
    ADD COLUMN origin_connection_generation NUMERIC(20,0),
    ADD CHECK ((origin_session_id IS NULL) = (origin_connection_generation IS NULL)),
    ADD CHECK (origin_connection_generation BETWEEN 1 AND 18446744073709551615);

GRANT INSERT(origin_session_id,origin_connection_generation)
    ON game_store_character_service_reservations TO oteryn_game_runtime;
