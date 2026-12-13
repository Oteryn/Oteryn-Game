-- Count the Platform sends of each coin operation. The worker commits the
-- increment before every send, so a terminal refusal can tell whether it answers
-- the first send (attempts = 1) or a retry whose earlier send may have committed.
-- Rows that exist before this migration may already have been sent with a lost
-- acknowledgement, so they start as already attempted (2): a refusal of them never
-- releases a held fee. New operations start at 0.
ALTER TABLE game_coin_operations
    ADD COLUMN attempts INTEGER NOT NULL DEFAULT 2 CHECK (attempts >= 0);
ALTER TABLE game_coin_operations ALTER COLUMN attempts SET DEFAULT 0;
-- The send counter is progress, not an intent term: it may only grow.
CREATE OR REPLACE FUNCTION game_coin_operation_terms() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='DELETE' OR (to_jsonb(NEW)-ARRAY['phase','last_error','next_attempt','held_gold','attempts']) IS DISTINCT FROM (to_jsonb(OLD)-ARRAY['phase','last_error','next_attempt','held_gold','attempts'])
  OR NEW.held_gold>OLD.held_gold OR NEW.attempts<OLD.attempts OR (OLD.phase=1 AND NEW.phase<>1) OR (OLD.phase=2 AND NEW.phase NOT IN(1,2)) THEN
  RAISE EXCEPTION 'immutable coin intent terms and monotonic progress' USING ERRCODE='23514';
 END IF;RETURN NEW;
END $$;
