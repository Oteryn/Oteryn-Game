-- One carried item buys the present second in one track, again and again: the fragrance of the
-- Lament of the Asuras (Crystal actions_fragrance.lua:3-12). The receipt still proves the exact
-- payment, and the stamp must be the time of this transaction.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_carried_repeatable_complete(game_quest_reward_sources)'::regprocedure);
    anchors TEXT[] := ARRAY[
        'timed_tome BOOLEAN := coalesce(',
        'OR (NOT timed_tome AND coalesce(p.plan->''state_ops'',''[]''::jsonb)<>''[]''::jsonb)',
        'OR (expected_xp_amount IS NULL AND NOT p.plan ? ''world_contribution'')',
        'OR (CASE WHEN timed_tome THEN NOT game_quest_reward_effects_valid('
    ];
    replacements TEXT[] := ARRAY[
        $declare$clock_refresh BOOLEAN := coalesce(
            jsonb_typeof(p.plan->'carried_item')='string'
            AND p.plan->'give'='null'::jsonb
            AND coalesce(p.plan->'experience','null'::jsonb)='null'::jsonb
            AND NOT p.plan ? 'world_contribution'
            AND p.plan->'storage'='[]'::jsonb
            AND p.plan->'take'=jsonb_build_array(jsonb_build_object(
                'item',p.plan->'carried_item','count',1))
            AND p.plan->'state_ops'=jsonb_build_array(jsonb_build_object(
                'track',p.plan#>'{state_ops,0,track}',
                'from','{"kind":"any"}'::jsonb,'effect','{"kind":"set_now"}'::jsonb)),
            false);
        timed_tome BOOLEAN := coalesce($declare$,
        $plan$OR (NOT timed_tome AND NOT clock_refresh
            AND coalesce(p.plan->'state_ops','[]'::jsonb)<>'[]'::jsonb)$plan$,
        $payment$OR (expected_xp_amount IS NULL AND NOT clock_refresh
                AND NOT p.plan ? 'world_contribution')$payment$,
        $receipt$OR (CASE WHEN timed_tome OR clock_refresh THEN NOT game_quest_reward_effects_valid($receipt$
    ];
BEGIN
    FOR i IN 1..cardinality(anchors) LOOP
        IF (length(body)-length(replace(body,anchors[i],'')))/length(anchors[i])<>1 THEN
            RAISE EXCEPTION 'Missing exact carried proof anchor % for the clock refresh', i;
        END IF;
        body := replace(body,anchors[i],replacements[i]);
    END LOOP;
    EXECUTE body;
    EXECUTE format('ALTER FUNCTION game_quest_carried_repeatable_complete(game_quest_reward_sources) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
