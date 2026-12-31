-- Condition-only harm contributes to a death without adding damage.
ALTER TABLE game_character_pvp_harm ADD COLUMN assist BOOLEAN NOT NULL DEFAULT false;
