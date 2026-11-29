-- Winter Update 2026 live moved the daily Bounty Reroll Token back to the
-- Bounty Task Board. Existing v2 receipts keep their frozen reward plan.
-- Reference: https://www.tibiawiki.com.br/wiki/Daily_Reward_System
ALTER TABLE public.game_character_daily_reward_claims
    DROP CONSTRAINT daily_v2_reward_spec,
    ADD CONSTRAINT daily_v2_reward_spec CHECK (
        (reward_version=1 AND reward_spec IS NULL) OR (
            reward_version=2 AND reward_spec IS NOT NULL
            AND NOT (reward_spec @> '[null]'::jsonb)
            AND jsonb_typeof(reward_spec)='array' AND jsonb_array_length(reward_spec)=6
            AND (reward_spec->>0)::integer BETWEEN 0 AND 10
            AND (reward_spec->>1)::integer BETWEEN 0 AND 2
            AND (reward_spec->>2)::integer BETWEEN 0 AND 1
            AND (reward_spec->>3)::integer IN (0,10,20,25,50)
            AND (reward_spec->>4)::integer IN (0,30,45,60)
            AND ((reward_spec->>3)::integer=0)=((reward_spec->>4)::integer=0)
            AND (reward_spec->>5)::integer IN (0,1)
            AND ((reward_spec->>0)::integer + (reward_spec->>1)::integer
                 + (reward_spec->>2)::integer + (reward_spec->>4)::integer
                 + (reward_spec->>5)::integer) > 0
        )
    );

DO $migration$
DECLARE
    body TEXT;
    before TEXT;
    after TEXT;
BEGIN
    SELECT pg_get_functiondef('public.game_daily_reward_delivery_guard()'::regprocedure)
        INTO STRICT body;
    FOR before, after IN SELECT * FROM (VALUES
        ('expected:=1 + CASE WHEN (c.reward_spec->>0)',
         'expected:=(c.reward_spec->>5)::integer + CASE WHEN (c.reward_spec->>0)'),
        ($old$WHEN 'BOUNTY_REROLL' THEN 1 ELSE -1 END$old$,
         $new$WHEN 'BOUNTY_REROLL' THEN (c.reward_spec->>5)::integer ELSE -1 END$new$),
        ('OR NOT EXISTS(SELECT 1 FROM public.game_character_bounty_reroll_token_entries WHERE claim_id=c.transaction_id)',
         'OR (((c.reward_spec->>5)::integer=1) IS DISTINCT FROM EXISTS('
         || 'SELECT 1 FROM public.game_character_bounty_reroll_token_entries WHERE claim_id=c.transaction_id))')
    ) AS edits(before, after)
    LOOP
        IF (length(body)-length(replace(body,before,'')))/length(before) <> 1 THEN
            RAISE EXCEPTION 'unexpected daily reward delivery guard shape: %', before;
        END IF;
        body := replace(body,before,after);
    END LOOP;
    EXECUTE body;
END $migration$;
