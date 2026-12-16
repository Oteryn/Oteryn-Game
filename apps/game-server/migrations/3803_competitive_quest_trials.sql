-- Shared competitive quest settlement. The primary key adjudicates across channels.
CREATE TABLE game_competitive_quest_winners (
    world_id uuid NOT NULL CHECK (game_node_is_uuid_v7(world_id)),
    trial_key text NOT NULL CHECK (octet_length(trial_key) BETWEEN 1 AND 256),
    round_start bigint NOT NULL,
    winner uuid REFERENCES game_character_roots(character_id) ON DELETE SET NULL,
    won_at bigint NOT NULL CHECK (won_at >= round_start),
    bonus_until bigint NOT NULL CHECK (bonus_until > won_at),
    respawn_rate integer NOT NULL CHECK (respawn_rate > 100),
    PRIMARY KEY (world_id, trial_key, round_start)
);

CREATE INDEX game_competitive_quest_winner_character
    ON game_competitive_quest_winners (winner, world_id, trial_key);
CREATE INDEX game_competitive_quest_bonus
    ON game_competitive_quest_winners (world_id, bonus_until);

CREATE TABLE game_competitive_quest_entries (
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    world_id uuid NOT NULL CHECK (game_node_is_uuid_v7(world_id)),
    trial_key text NOT NULL CHECK (octet_length(trial_key) BETWEEN 1 AND 256),
    round_start bigint NOT NULL,
    PRIMARY KEY (character_id, world_id, trial_key)
);

REVOKE ALL ON game_competitive_quest_winners, game_competitive_quest_entries FROM PUBLIC;
GRANT SELECT, INSERT ON game_competitive_quest_winners TO oteryn_game_runtime;
GRANT SELECT, INSERT, UPDATE ON game_competitive_quest_entries TO oteryn_game_runtime;
GRANT SELECT ON game_competitive_quest_winners, game_competitive_quest_entries TO oteryn_game_control;
