-- NULL means an unacknowledged request may still commit. Pre-upgrade intents
-- have no attempt history, so only newly prepared operations start known idle.
ALTER TABLE game_coin_operations ADD COLUMN reservation_attempts uuid[];
ALTER TABLE game_coin_operations ALTER COLUMN reservation_attempts SET DEFAULT '{}';

-- Keep the immutable economic terms and phase transitions from 2507. Attempt
-- tracking, like next_attempt, is worker progress, never an intent parameter.
CREATE OR REPLACE FUNCTION game_coin_operation_terms() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE progress text[] := ARRAY['phase','last_error','next_attempt','held_gold','reservation_attempts'];
BEGIN
 IF TG_OP='DELETE' OR (to_jsonb(NEW)-progress) IS DISTINCT FROM (to_jsonb(OLD)-progress)
  OR NEW.held_gold>OLD.held_gold OR (OLD.phase=1 AND NEW.phase<>1) OR (OLD.phase=2 AND NEW.phase NOT IN(1,2))
  OR (OLD.reservation_attempts IS NULL AND NEW.reservation_attempts IS NOT NULL) THEN
  RAISE EXCEPTION 'immutable coin intent terms and monotonic progress' USING ERRCODE='23514';
 END IF;RETURN NEW;
END $$;
