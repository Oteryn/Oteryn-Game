
CREATE INDEX game_character_quest_states_memorial_idx
 ON game_character_quest_states (quest_key, character_id)
 WHERE completed_character_revision IS NOT NULL;
