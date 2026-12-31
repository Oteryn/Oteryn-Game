-- Build and death receipts already record milliseconds.
DO $$
DECLARE
 definition TEXT := pg_get_functiondef('public.game_journal_capture_skills()'::regprocedure);
 anchor CONSTANT TEXT := 'NEW.committed_at*1000';
BEGIN
 IF (length(definition)-length(replace(definition,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'Expected one skill history timestamp conversion';
 END IF;
 EXECUTE replace(definition,anchor,'NEW.committed_at');
END $$;
