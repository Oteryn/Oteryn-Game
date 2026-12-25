-- Doubleday issues and replaces the paired survey tools through the existing
-- NPC batch mint. Bind each batch to its exact monotone equipment epoch.
DO $migration$
DECLARE body TEXT;
 anchor TEXT := $anchor$        input := p_transition||'/'||(counter->>'after');
    END IF;$anchor$;
 replacement TEXT := $replacement$        input := p_transition||'/'||(counter->>'after');
    ELSIF p_plan->>'quest'='oteryn:quest.oramond_quest'
        AND p_transition IN ('oteryn:quest-npc/oramond_quest/doubleday/probe-accept',
                             'oteryn:quest-npc/oramond_quest/doubleday/equipment-replace') THEN
        SELECT value INTO STRICT counter FROM jsonb_array_elements(p_plan->'tracks')
            WHERE value->>'key'='oteryn:quest-progress/oramond/survey-equipment-epoch';
        IF (counter->>'before')::NUMERIC IS NULL OR (counter->>'before')::NUMERIC < 0
            OR (counter->>'after')::NUMERIC IS DISTINCT FROM (counter->>'before')::NUMERIC+1 THEN
            RAISE EXCEPTION 'survey equipment epoch must advance once' USING ERRCODE='23514';
        END IF;
        input := p_transition||'/'||(counter->>'after');
    END IF;$replacement$;
BEGIN
    SELECT pg_get_functiondef('game_quest_npc_reward_claim_key(jsonb,text)'::regprocedure) INTO STRICT body;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'unexpected NPC claim key function';
    END IF;
    EXECUTE replace(body,anchor,replacement);
END $migration$;
