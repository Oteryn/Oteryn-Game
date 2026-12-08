-- The authored Phosphorus sequence uses its Channel's joined halls. The
-- catalogue key is also the durable difficulty context and record identity.
INSERT INTO game_boss_room_catalogue (
    boss_key, content_revision, boss_creature_key, minimum_players, maximum_players,
    minimum_level, cooldown_seconds, time_limit_seconds, lever_positions, room_template_key,
    reward_key, enabled, template_revision, entry_positions, exit_position, boss_position,
    after_kill_seconds
) VALUES (
    'oteryn:boss.phosphorus', 'content-1', 'oteryn:creature.phosphorus', 1, 5,
    300, 244800, 1200,
    '[{"x":33679,"y":32750,"floor":15},{"x":33677,"y":32751,"floor":15},{"x":33678,"y":32751,"floor":15},{"x":33680,"y":32751,"floor":15},{"x":33681,"y":32751,"floor":15}]',
    'oteryn:quest-callback/authored-make-believe/phosphorus-lever', 'oteryn:boss.phosphorus',
    true, 'crystal-201189f',
    '[{"x":33743,"y":32753,"floor":15},{"x":33742,"y":32753,"floor":15},{"x":33744,"y":32753,"floor":15},{"x":33742,"y":32754,"floor":15},{"x":33744,"y":32754,"floor":15}]',
    '{"x":33679,"y":32752,"floor":15}', '{"x":33743,"y":32749,"floor":15}', 0
) ON CONFLICT (boss_key) DO NOTHING;

CREATE TABLE game_phosphorus_world_attempts (
    difficulty_context_id UUID PRIMARY KEY REFERENCES game_boss_difficulty_contexts(context_id),
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    scope_generation NUMERIC(20,0) NOT NULL CHECK (scope_generation BETWEEN 1 AND 18446744073709551615),
    difficulty SMALLINT NOT NULL CHECK (difficulty BETWEEN 1 AND 28),
    opened_at BIGINT NOT NULL CHECK (opened_at >= 0),
    deadline BIGINT NOT NULL CHECK (deadline = opened_at + 1200000),
    terminal_at BIGINT,
    death_id UUID,
    victory BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (world_id, death_id),
    CHECK (terminal_at IS NULL OR terminal_at BETWEEN opened_at AND deadline),
    CHECK (death_id IS NULL OR terminal_at IS NOT NULL),
    CHECK (NOT victory OR death_id IS NOT NULL)
);
CREATE UNIQUE INDEX game_phosphorus_world_attempts_unsettled
    ON game_phosphorus_world_attempts(world_id, channel_id, scope_generation)
    WHERE terminal_at IS NULL;

CREATE TABLE game_phosphorus_world_attempt_participants (
    difficulty_context_id UUID NOT NULL REFERENCES game_phosphorus_world_attempts(difficulty_context_id),
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    game_session_id UUID NOT NULL,
    character_lease_generation NUMERIC(20,0) NOT NULL CHECK (character_lease_generation BETWEEN 1 AND 18446744073709551615),
    PRIMARY KEY (difficulty_context_id, character_id),
    UNIQUE (difficulty_context_id, game_session_id)
);
CREATE INDEX game_phosphorus_world_attempt_participant_character
    ON game_phosphorus_world_attempt_participants(character_id, difficulty_context_id);

REVOKE ALL ON game_phosphorus_world_attempts, game_phosphorus_world_attempt_participants FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_phosphorus_world_attempts TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_phosphorus_world_attempt_participants TO oteryn_game_runtime;
