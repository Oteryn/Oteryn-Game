-- A replacement uses the same reset entitlement as an ordinary daily claim.
-- Both actions are immutable command receipts. The existing claim trigger
-- checks the committed World reset day and requires one granted token.
CREATE UNIQUE INDEX game_task_board_daily_claim_or_replace_once
    ON game_task_board_receipts(character_id,world_id,((reply->'data'->>'daily_bounty_claim_day')::bigint))
    WHERE action IN ('"ClaimDailyBountyToken"'::jsonb,'"ReplaceOldestBountyToken"'::jsonb)
        AND refusal='null'::jsonb;

CREATE CONSTRAINT TRIGGER game_task_board_replace_daily_guard
    AFTER INSERT ON game_task_board_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    WHEN (NEW.action='"ReplaceOldestBountyToken"'::jsonb AND NEW.refusal='null'::jsonb)
    EXECUTE FUNCTION game_task_board_daily_bounty_guard();

-- One debit and one grant leave the shared quantity ledger unchanged.
-- The receipt and board checkpoint carry the replacement's provenance.
CREATE FUNCTION game_task_board_replace_oldest_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    days JSONB := NEW.reply->'data'->'reroll_token_days';
BEGIN
    IF (NEW.effects->>'reroll_tokens_spent')::bigint IS DISTINCT FROM 1
        OR (NEW.reply->>'reroll_tokens')::bigint IS DISTINCT FROM 10
        OR jsonb_array_length(days) IS DISTINCT FROM 10
        OR days->9 IS DISTINCT FROM NEW.reply->'data'->'daily_bounty_claim_day'
        OR NOT EXISTS (
            SELECT 1 FROM game_character_bounty_reroll_tokens
            WHERE character_id=NEW.character_id AND world_id=NEW.world_id AND balance=10
        ) THEN
        RAISE EXCEPTION 'replacement requires a full bounty token balance and a fresh daily token'
            USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_task_board_replace_oldest_guard() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_task_board_replace_oldest_guard() FROM PUBLIC;

CREATE CONSTRAINT TRIGGER game_task_board_replace_oldest_guard
    AFTER INSERT ON game_task_board_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    WHEN (NEW.action='"ReplaceOldestBountyToken"'::jsonb AND NEW.refusal='null'::jsonb)
    EXECUTE FUNCTION game_task_board_replace_oldest_guard();
