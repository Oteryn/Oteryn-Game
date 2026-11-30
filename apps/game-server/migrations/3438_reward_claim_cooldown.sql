-- The latest successful mint owns the rolling window. Earlier mint receipts
-- remain immutable and continue to answer their original commands.
ALTER TABLE game_reward_claims DROP CONSTRAINT game_reward_claims_next_allowed_at_check;
ALTER TABLE game_reward_claims ADD CHECK (
    next_allowed_at IS NULL OR (
        next_allowed_at > claimed_at
        AND next_allowed_at - claimed_at <= 65535::bigint * 3600000
        AND (next_allowed_at - claimed_at) % 3600000 = 0
    )
);

CREATE FUNCTION game_reward_claim_cooldown_update() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'UPDATE' THEN
        RAISE EXCEPTION 'RewardClaim history is immutable' USING ERRCODE = '23514';
    END IF;
    IF (NEW.character_id, NEW.claim_family, NEW.claim_production_key)
        IS DISTINCT FROM (OLD.character_id, OLD.claim_family, OLD.claim_production_key)
        OR NEW.claimed_transaction_id = OLD.claimed_transaction_id
        OR NEW.next_allowed_at IS NULL
        OR LEAST(NEW.claimed_at, floor(extract(epoch FROM statement_timestamp())*1000)::bigint)
            < COALESCE(OLD.next_allowed_at,
            OLD.claimed_at + (NEW.next_allowed_at - NEW.claimed_at)) THEN
        RAISE EXCEPTION 'RewardClaim cooldown has not elapsed' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER game_reward_claim_immutable ON game_reward_claims;
CREATE TRIGGER game_reward_claim_immutable BEFORE UPDATE OR DELETE ON game_reward_claims
    FOR EACH ROW EXECUTE FUNCTION game_reward_claim_cooldown_update();

DROP TRIGGER game_reward_claim_proven ON game_reward_claims;
CREATE CONSTRAINT TRIGGER game_reward_claim_proven
    AFTER INSERT OR UPDATE ON game_reward_claims
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    EXECUTE FUNCTION game_reward_claim_proven();

DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_reward_claim_mint_consistency_guard()'::regprocedure);
    original CONSTANT TEXT := 'AND c.next_allowed_at IS NULL)';
    replacement CONSTANT TEXT := 'AND (c.next_allowed_at IS NULL OR c.claimed_at = NEW.committed_at))';
BEGIN
    IF (length(body) - length(replace(body, original, ''))) / length(original) <> 1 THEN
        RAISE EXCEPTION 'unexpected RewardClaim mint consistency guard';
    END IF;
    EXECUTE replace(body, original, replacement);
    EXECUTE format('ALTER FUNCTION game_reward_claim_cooldown_update() SET search_path = pg_catalog, %I, pg_temp', current_schema());
END
$migration$;

REVOKE ALL ON FUNCTION game_reward_claim_cooldown_update() FROM PUBLIC;
GRANT UPDATE (claim_revision_ref, next_allowed_at, claimed_transaction_id, claimed_at)
    ON game_reward_claims TO oteryn_game_runtime;
