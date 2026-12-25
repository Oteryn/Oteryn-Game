-- 3713 and 3801 each replaced game_coin_operation_terms with one progress column.
-- Both reservation_attempts and attempts are worker progress, never intent terms:
-- the send counter only grows, and an unacknowledged reservation history (NULL)
-- never becomes known again.
CREATE OR REPLACE FUNCTION game_coin_operation_terms() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE progress text[] := ARRAY['phase','last_error','next_attempt','held_gold','reservation_attempts','attempts'];
BEGIN
 IF TG_OP='DELETE' OR (to_jsonb(NEW)-progress) IS DISTINCT FROM (to_jsonb(OLD)-progress)
  OR NEW.held_gold>OLD.held_gold OR NEW.attempts<OLD.attempts
  OR (OLD.phase=1 AND NEW.phase<>1) OR (OLD.phase=2 AND NEW.phase NOT IN(1,2))
  OR (OLD.reservation_attempts IS NULL AND NEW.reservation_attempts IS NOT NULL) THEN
  RAISE EXCEPTION 'immutable coin intent terms and monotonic progress' USING ERRCODE='23514';
 END IF;RETURN NEW;
END $$;
