-- November 25 release adjustment (CipSoft news 9085). Old receipts froze one
-- wall token. New wall receipts freeze zero. Both retain their original proofs.
ALTER TABLE game_character_daily_reward_claims DROP CONSTRAINT IF EXISTS daily_v2_reward_spec;
ALTER TABLE game_character_daily_reward_claims ADD CONSTRAINT daily_v2_reward_spec CHECK ((reward_version=1 AND reward_spec IS NULL) OR
        (reward_version=2 AND reward_spec IS NOT NULL AND NOT (reward_spec @> '[null]'::jsonb) AND jsonb_typeof(reward_spec)='array' AND jsonb_array_length(reward_spec)=6
         AND (reward_spec->>0)::integer BETWEEN 0 AND 10
         AND (reward_spec->>1)::integer BETWEEN 0 AND 2
         AND (reward_spec->>2)::integer BETWEEN 0 AND 1
         AND (reward_spec->>3)::integer IN(0,10,20,25,50)
         AND (reward_spec->>4)::integer IN(0,30,45,60)
         AND ((reward_spec->>3)::integer=0)=((reward_spec->>4)::integer=0)
         AND (reward_spec->>5)::integer IN (0,1)));

DO $migration$
DECLARE
    body text := pg_get_functiondef('public.game_daily_reward_delivery_guard()'::regprocedure);
    old_count text := 'expected:=1 + CASE';
    old_quantity text := 'WHEN ''BOUNTY_REROLL'' THEN 1 ELSE';
    old_ledger text := 'OR NOT EXISTS(SELECT 1 FROM public.game_character_bounty_reroll_token_entries WHERE claim_id=c.transaction_id)';
    inbox_proof text := 'IF NEW.kind IN(''ITEM'',''TEMPLE_SCROLL'')';
BEGIN
    IF strpos(body, old_count) = 0 OR strpos(body, old_quantity) = 0 OR strpos(body, old_ledger) = 0 THEN
        RAISE EXCEPTION 'unexpected daily reward delivery guard';
    END IF;
    body := replace(body, old_count, 'expected:=(c.reward_spec->>5)::integer + CASE');
    body := replace(body, old_quantity, 'WHEN ''BOUNTY_REROLL'' THEN (c.reward_spec->>5)::integer ELSE');
    body := replace(body, old_ledger,
        'OR (((c.reward_spec->>5)::integer = 1) <> EXISTS(SELECT 1 FROM public.game_character_bounty_reroll_token_entries WHERE claim_id=c.transaction_id))');
    EXECUTE body;

    -- The command proof runs once. Enforce the frozen spec on later line inserts too.
    body := pg_get_functiondef('public.game_daily_reward_line_guard()'::regprocedure);
    IF strpos(body, inbox_proof) = 0 THEN
        RAISE EXCEPTION 'unexpected daily reward line guard';
    END IF;
    EXECUTE replace(body, inbox_proof, $proof$IF NEW.kind='BOUNTY_REROLL' AND (
        c.reward_version<>2 OR NEW.quantity IS DISTINCT FROM (c.reward_spec->>5)::integer
        OR NEW.delivering_transaction_id IS DISTINCT FROM c.transaction_id) THEN
        RAISE EXCEPTION 'daily bounty token line differs from frozen claim' USING ERRCODE='23514';
    END IF;
    $proof$ || inbox_proof);
END $migration$;
