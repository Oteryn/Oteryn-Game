-- Character pages use the earliest grant for each key on the current account.
CREATE INDEX game_account_achievement_requests_character
    ON game_account_achievement_grant_requests (character_id, account_id, achievement_key, earned_at);
