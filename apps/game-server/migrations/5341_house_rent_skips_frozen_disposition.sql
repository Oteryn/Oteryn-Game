-- A house whose disposition is already frozen (state 2 or 3, not yet released) is
-- leaving this tenure. Normal rent collection must not charge for it.
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_house_rent_tick_for_disposition(uuid,uuid,numeric,bytea,uuid)'::regprocedure);
    old := '    OR rs.grace_ownership_generation IS DISTINCT FROM hp.ownership_generation)';
    new := old || '
   AND NOT EXISTS(SELECT 1 FROM game_house_dispositions fd WHERE fd.world_id=hp.world_id AND fd.house_key=hp.house_key
    AND (fd.owner_character_id,fd.ownership_revision)=(hp.owner_character_id,hp.ownership_generation)
    AND fd.state IN(2,3) AND fd.released_at IS NULL)';
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'house rent has an unknown normal scan';
    END IF;
    body := replace(body,old,new);
    -- The scan read an older snapshot. Lock the disposition before the debit; a worker that
    -- holds it is freezing or releasing this house, so this pass leaves the rent alone.
    old := ' IF target_move_out IS NULL THEN
  SELECT * INTO b FROM game_account_bank_balances';
    new := ' IF target_move_out IS NULL THEN
  BEGIN
   SELECT * INTO competing FROM game_house_dispositions d WHERE d.world_id=w
    AND d.house_key=p.house_key AND d.state<>4 AND d.released_at IS NULL FOR UPDATE NOWAIT;
  EXCEPTION WHEN lock_not_available THEN
   changed:=FALSE; RETURN;
  END;
  IF competing.state IN(2,3)
   AND (competing.owner_character_id,competing.ownership_revision)=(p.owner_character_id,p.ownership_generation)
  THEN changed:=TRUE; RETURN; END IF;
  SELECT * INTO b FROM game_account_bank_balances';
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'house rent has an unknown debit';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
