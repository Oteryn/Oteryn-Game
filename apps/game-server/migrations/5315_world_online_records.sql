-- The most players that were ever online in a World at once (Crystal Game::checkPlayersRecord,
-- which keeps `players_record` per server). It is raised only and is not a player's value.
CREATE TABLE game_world_online_records (
 world_id UUID PRIMARY KEY CHECK (game_node_is_uuid_v7(world_id)),
 players INTEGER NOT NULL CHECK (players > 0),
 reached_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp()
);

CREATE FUNCTION game_world_online_record_rises() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.world_id<>OLD.world_id OR NEW.players<=OLD.players THEN
  RAISE EXCEPTION 'an online record only rises' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER game_world_online_record_rises BEFORE UPDATE ON game_world_online_records
 FOR EACH ROW EXECUTE FUNCTION game_world_online_record_rises();

REVOKE ALL ON game_world_online_records FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_online_records TO oteryn_game_runtime;
GRANT SELECT ON game_world_online_records TO oteryn_game_control;
