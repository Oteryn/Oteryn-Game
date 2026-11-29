-- Append Cleansing Conqueror to the stable Oteryn title catalogue.
ALTER TABLE game_character_titles DROP CONSTRAINT game_character_titles_title_check;
ALTER TABLE game_character_titles ADD CONSTRAINT game_character_titles_title_check
 CHECK (title BETWEEN 1 AND 96);
ALTER TABLE game_character_title_selection DROP CONSTRAINT game_character_title_selection_title_check;
ALTER TABLE game_character_title_selection ADD CONSTRAINT game_character_title_selection_title_check
 CHECK (title IS NULL OR title BETWEEN 1 AND 96);
