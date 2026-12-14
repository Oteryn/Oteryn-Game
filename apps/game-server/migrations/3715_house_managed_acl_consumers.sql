-- The editor also keeps the public spell list ID. Bind its storage key
-- separately so a door's source number cannot stand in for its coordinates.
ALTER TABLE game_house_editors ADD COLUMN management_list_key TEXT;
