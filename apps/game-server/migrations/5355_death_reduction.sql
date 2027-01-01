-- Older immutable receipts did not record the opponent level sum.
ALTER TABLE game_character_death_receipts
 ADD COLUMN unfair_reduction_percent smallint
 CHECK (unfair_reduction_percent BETWEEN 0 AND 80);
