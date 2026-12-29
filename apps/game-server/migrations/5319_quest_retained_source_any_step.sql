-- A quest step may ask for a USE of an item that stays with the Character, such as the Jade
-- Dragon Head on Draconia (quest-reward/graveborn/arrival) or a detector survey. The receipt
-- guards named six of those steps and their items, so each further step was refused at commit.
-- The step's own plan names its item. The guards keep every proof of that item: the plan takes
-- and gives nothing else, presents exactly this item, and the Character carries the instance.
DO $retained_source$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    named CONSTANT TEXT := 'NEW\.plan->>''carried_item'' IS DISTINCT FROM \(CASE NEW\.transition_key.*?\mEND\)';
BEGIN
    IF regexp_count(body, named) <> 1 THEN
        RAISE EXCEPTION 'Retained source guard changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE regexp_replace(body, named,
        'jsonb_typeof(NEW.plan->''carried_item'') IS DISTINCT FROM ''string''');
END $retained_source$;

ALTER TABLE game_quest_reward_sources
    DROP CONSTRAINT game_quest_reward_retained_source_check,
    ADD CONSTRAINT game_quest_reward_retained_source_check CHECK (
        (retained_detector IS NULL AND detector_intent IS NULL)
        OR (retained_detector IS NOT NULL AND detector_intent IS NOT NULL
            AND octet_length(detector_intent) BETWEEN 1 AND 4096)
    );
