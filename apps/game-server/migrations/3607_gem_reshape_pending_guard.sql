-- Both generations of the Atelier writer serialize on the Character root.
-- A deferred failure rolls back the receipt, gem update and both payment debits.
DO $guard$
DECLARE body TEXT;
 anchor CONSTANT TEXT:=' SELECT * INTO offer FROM game_atelier_reshape_offers WHERE character_id=a.character_id AND offer_id=a.occurrence;';
BEGIN
 body:=pg_get_functiondef('game_atelier_assets_guard()'::regprocedure);
 IF position('Atelier gem has a pending reshape offer' IN body)>0 THEN RETURN; END IF;
 IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'missing 3606 paid reshape anchor'; END IF;
 EXECUTE replace(body,anchor,$pending$ IF EXISTS (
  SELECT 1 FROM game_atelier_reshape_offers pending
  WHERE pending.character_id=a.character_id AND NOT pending.resolved
    AND (a.outcome_json->'gems'->(pending.gem_snapshot->>'id'))-'domain'-'vessel'
        IS DISTINCT FROM (before_state->'gems'->(pending.gem_snapshot->>'id'))-'domain'-'vessel'
 ) THEN
  RAISE EXCEPTION 'Atelier gem has a pending reshape offer' USING ERRCODE='23514';
 END IF;
$pending$ || anchor);
END $guard$;
