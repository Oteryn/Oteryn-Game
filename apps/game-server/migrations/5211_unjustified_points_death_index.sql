-- The death list of a character looks its unjustified points up by death occurrence.
-- The column references the death receipt and had no index of its own.
CREATE INDEX game_character_unjustified_points_death
    ON game_character_unjustified_points (death_occurrence_id);
