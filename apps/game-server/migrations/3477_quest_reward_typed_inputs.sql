-- Check the retained fluid state of each retired typed vessel alongside the
-- existing exact aggregate debit, quest receipt and native MINT checks.
DO $migration$
DECLARE body TEXT; insert_at INTEGER;
BEGIN
    body := pg_get_functiondef('game_quest_reward_complete()'::regprocedure);
    insert_at := regexp_instr(body, E'\\mBEGIN\\M', 1, 1, 1, 'i');
    IF insert_at = 0 THEN
        RAISE EXCEPTION 'missing quest reward guard body';
    END IF;
    EXECUTE overlay(body placing $guard$
    FOR expected IN SELECT value FROM jsonb_array_elements(NEW.plan->'take')
        WHERE value ? 'fluid_subtype'
    LOOP
        IF jsonb_typeof(expected->'fluid_subtype') IS DISTINCT FROM 'number'
            OR (expected->>'fluid_subtype')::NUMERIC NOT BETWEEN 1 AND 255
            OR (expected->>'fluid_subtype')::NUMERIC <> trunc((expected->>'fluid_subtype')::NUMERIC)
            OR jsonb_typeof(expected->'count') IS DISTINCT FROM 'number'
            OR (expected->>'count')::NUMERIC NOT BETWEEN 1 AND 65535
            OR (expected->>'count')::NUMERIC <> trunc((expected->>'count')::NUMERIC)
            OR (NEW.transition_key = 'oteryn:quest-reward/unnatural-selection/firewater-return'
                AND (expected->>'count')::NUMERIC IS DISTINCT FROM 1) THEN
            RAISE EXCEPTION 'invalid quest reward typed fluid input' USING ERRCODE='23514';
        END IF;
        SELECT coalesce(sum(c.quantity), 0) INTO actual
            FROM game_quest_callback_consumptions c
            JOIN game_item_fluid_states f USING (item_instance_id)
            JOIN game_item_instances i USING (item_instance_id)
            WHERE c.character_id=NEW.character_id AND c.cause_id=NEW.cause_id
                AND c.cause_ordinal=NEW.cause_ordinal AND c.transition_key=NEW.transition_key
                AND c.before_item->>'definition_production_key'=expected->>'item'
                AND c.location_kind IN ('container','nested','backpack','equipment')
                AND c.replacement IS NULL AND c.created_xact_id=pg_current_xact_id()
                AND f.fluid_subtype=(expected->>'fluid_subtype')::SMALLINT
                AND i.lifecycle=2 AND i.last_transaction_id=c.transaction_id;
        IF actual IS DISTINCT FROM (expected->>'count')::NUMERIC THEN
            RAISE EXCEPTION 'quest reward lacks exact typed fluid debit' USING ERRCODE='23514';
        END IF;
    END LOOP;
$guard$ from insert_at for 0);
END
$migration$;
