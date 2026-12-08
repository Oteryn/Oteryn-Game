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

-- Mountain Spirits retain the icicle chisel and consume exactly one ice cube.
-- The ordinary craft proof still checks both items' custody and the exact mint.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor CONSTANT TEXT := 'ELSIF (NOT NEW.consume_source OR NEW.recipe=''oteryn:gathering.crystal'') AND NEW.recipe<>''oteryn:skinning.crystal'' THEN';
    replacement CONSTANT TEXT := $craft$
    ELSIF NEW.recipe = 'oteryn:quest-craft/within-the-tides/beautiful-ice-flowers' THEN
        IF NEW.consume_source
            OR NEW.before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i39578'
            OR NEW.before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
            OR NEW.ingredient_item_instance_id IS NULL
            OR NEW.ingredient_count IS DISTINCT FROM 1
            OR NEW.ingredient_consumed_quantity IS DISTINCT FROM 1
            OR NEW.ingredient_before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i7441'
            OR NEW.ingredient_before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
            OR jsonb_array_length(NEW.outputs) IS DISTINCT FROM 1
            OR NEW.outputs->0->>'key' IS DISTINCT FROM 'oteryn:item.tibia.i39580'
            OR NEW.outputs->0->>'revision' IS DISTINCT FROM 'definition-r1'
            OR NEW.outputs->0->>'count' IS DISTINCT FROM '1'
        THEN RAISE EXCEPTION 'ice flowers require one ice cube and the retained icicle chisel' USING ERRCODE='23514';
        END IF;
    $craft$;
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing retained craft admission';
    END IF;
    EXECUTE replace(body, anchor, replacement || anchor);
END $migration$;

-- Each constellation requires that the exact selected chart remains with its owner.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    anchor CONSTANT TEXT := 'ELSE ''oteryn:item.tibia.i19205''';
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing retained survey tool admission';
    END IF;
    EXECUTE replace(body, anchor, $chart$
            WHEN 'oteryn:quest-reward/within-the-tides/chart-smaller-rose' THEN 'oteryn:item.tibia.i39136'
            WHEN 'oteryn:quest-reward/within-the-tides/chart-southern-crab' THEN 'oteryn:item.tibia.i39136'
            WHEN 'oteryn:quest-reward/within-the-tides/chart-turtle' THEN 'oteryn:item.tibia.i39136'
$chart$ || anchor);
END $migration$;

ALTER TABLE game_quest_reward_sources
    DROP CONSTRAINT game_quest_reward_retained_source_check,
    ADD CONSTRAINT game_quest_reward_retained_source_check CHECK (
        (retained_detector IS NULL AND detector_intent IS NULL)
        OR (retained_detector IS NOT NULL AND detector_intent IS NOT NULL
            AND octet_length(detector_intent) BETWEEN 1 AND 4096
            AND transition_key IN ('oteryn:quest-reward/ferumbras-rift-runner',
                                   'oteryn:quest-reward/l12-spike-tracking-survey-1',
                                   'oteryn:quest-reward/l12-spike-tracking-survey-2',
                                   'oteryn:quest-reward/within-the-tides/chart-smaller-rose',
                                   'oteryn:quest-reward/within-the-tides/chart-southern-crab',
                                   'oteryn:quest-reward/within-the-tides/chart-turtle'))
    );
