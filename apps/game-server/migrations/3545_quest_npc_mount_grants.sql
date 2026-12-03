-- A paid NPC mount must participate in the same deferred proof as its
-- exact carried inputs and quest receipt.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_reward_grant_keys(jsonb)'::regprocedure);
    anchor CONSTANT TEXT := '    RETURN v_keys;';
BEGIN
    IF strpos(body, anchor) = 0 THEN
        RAISE EXCEPTION 'missing quest grant-key return';
    END IF;
    EXECUTE replace(body, anchor, $patch$
    IF v_plan ? 'mount' THEN
        IF jsonb_typeof(v_plan->'mount') IS DISTINCT FROM 'string'
            OR (v_plan->>'mount') !~ '^oteryn:content[.]mount[.][a-z0-9_]+$'
            OR length(v_plan->>'mount') > 160
            OR cardinality(v_keys) <> 0 THEN
            RAISE EXCEPTION 'invalid quest mount target' USING ERRCODE='23514';
        END IF;
        RETURN ARRAY[(v_plan->>'mount') || '/quest-grant'];
    END IF;
    RETURN v_keys;
$patch$);
END $migration$;

ALTER TABLE game_quest_reward_sources ADD CONSTRAINT game_quest_reward_mount_grant_check
    CHECK (NOT (plan ? 'mount') OR (
        jsonb_typeof(plan->'take') = 'array'
        AND jsonb_array_length(plan->'take') BETWEEN 1 AND 16
        AND grant_keys = game_quest_reward_grant_keys(plan)
    ) IS TRUE);
