-- Gnomadness grants Ripptor without an item payment. Keep its exact reward
-- shape under the deferred quest completion and appearance receipt checks.
ALTER TABLE game_quest_reward_sources
    DROP CONSTRAINT game_quest_reward_mount_grant_check,
    ADD CONSTRAINT game_quest_reward_mount_grant_check CHECK (NOT (plan ? 'mount') OR (
        grant_keys = game_quest_reward_grant_keys(plan)
        AND CASE WHEN transition_key = 'oteryn:quest-reward/gnomadness-ripptor' THEN
            plan->>'npc' = 'oteryn:npc.gnomadness'
            AND plan->>'mount' = 'oteryn:content.mount.noxious_ripptor'
            AND plan->'take' = '[]'::jsonb
            AND plan->'give' = 'null'::jsonb
            AND NOT (plan ? 'fee' OR plan ? 'carried_item')
        ELSE (
            (NOT (plan ? 'carried_item') AND jsonb_typeof(plan->'take') = 'array'
                AND jsonb_array_length(plan->'take') BETWEEN 1 AND 16)
            OR (transition_key = 'oteryn:quest-reward/ferumbras-rift-runner'
                AND plan->>'mount' = 'oteryn:content.mount.rift_runner'
                AND plan->'requires_completed_quests' IS NOT DISTINCT FROM
                    '["oteryn:quest.ferumbras_ascension_quest"]'::jsonb
                AND retained_detector IS NOT NULL)
        ) END
    ) IS TRUE);
