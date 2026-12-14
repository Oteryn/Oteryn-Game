-- Extend the selected-item custody proof to the retained Mysterious Scroll.
-- The existing receipt columns also bind exact USE intent for replay.
DO $migration$
DECLARE
    old_check TEXT;
    body TEXT := pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    item_anchor CONSTANT TEXT := 'NEW.plan->>''carried_item'' IS DISTINCT FROM ''oteryn:item.tibia.i19205''';
    present_anchor CONSTANT TEXT := 'NEW.plan->''present'' IS DISTINCT FROM ''[{"item":"oteryn:item.tibia.i19205","count":1}]''::jsonb';
BEGIN
    SELECT conname INTO STRICT old_check FROM pg_constraint
        WHERE conrelid = 'game_quest_reward_sources'::regclass AND contype = 'c'
            AND strpos(pg_get_constraintdef(oid), 'detector_intent') > 0
            AND strpos(pg_get_constraintdef(oid), 'retained_detector') > 0;
    IF strpos(body, item_anchor) = 0 OR strpos(body, present_anchor) = 0 THEN
        RAISE EXCEPTION 'missing retained item proof';
    END IF;
    EXECUTE format('ALTER TABLE game_quest_reward_sources DROP CONSTRAINT %I', old_check);
    EXECUTE replace(replace(body, item_anchor, $item$
        NEW.plan->>'carried_item' IS DISTINCT FROM (CASE NEW.transition_key
            WHEN 'oteryn:quest-reward/ferumbras-rift-runner' THEN 'oteryn:item.tibia.i22865'
            ELSE 'oteryn:item.tibia.i19205'
        END)
$item$), present_anchor, $present$
        NEW.plan->'present' IS DISTINCT FROM
            jsonb_build_array(jsonb_build_object('item', NEW.plan->>'carried_item', 'count', 1))
$present$);
END $migration$;

ALTER TABLE game_quest_reward_sources
    ADD CONSTRAINT game_quest_reward_retained_source_check CHECK (
        (retained_detector IS NULL AND detector_intent IS NULL)
        OR (retained_detector IS NOT NULL AND detector_intent IS NOT NULL
            AND octet_length(detector_intent) BETWEEN 1 AND 4096
            AND transition_key IN ('oteryn:quest-reward/ferumbras-rift-runner',
                                   'oteryn:quest-reward/l12-spike-tracking-survey-1',
                                   'oteryn:quest-reward/l12-spike-tracking-survey-2'))
    ),
    DROP CONSTRAINT game_quest_reward_mount_grant_check,
    ADD CONSTRAINT game_quest_reward_mount_grant_check CHECK (NOT (plan ? 'mount') OR (
        grant_keys = game_quest_reward_grant_keys(plan)
        AND (
            (NOT (plan ? 'carried_item') AND jsonb_typeof(plan->'take') = 'array'
                AND jsonb_array_length(plan->'take') BETWEEN 1 AND 16)
            OR (transition_key = 'oteryn:quest-reward/ferumbras-rift-runner'
                AND plan->>'mount' = 'oteryn:content.mount.rift_runner'
                AND plan->'requires_completed_quests' IS NOT DISTINCT FROM
                    '["oteryn:quest.ferumbras_ascension_quest"]'::jsonb
                AND retained_detector IS NOT NULL)
        )
    ) IS TRUE);
