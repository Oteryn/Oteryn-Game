-- HOUSEOWN0-RL-09: write the ban in the fenced personal release transaction,
-- while the locked property still carries the evicted account.
DO $migration$
DECLARE
 release_body TEXT := pg_get_functiondef('game_house_move_out_release(uuid)'::regprocedure);
 slot_release TEXT := 'DELETE FROM game_account_housing_slots WHERE account_id=p.owner_account_id AND world_id=d.world_id;';
 ban_write TEXT := $ban$
 IF d.cause='EVICTION' THEN
  INSERT INTO game_account_house_bans(account_id,world_id,banned_until)
   VALUES(p.owner_account_id,d.world_id,clock_timestamp()+interval '30 days')
   ON CONFLICT(account_id,world_id) DO UPDATE
    SET banned_until=greatest(game_account_house_bans.banned_until,EXCLUDED.banned_until);
 END IF;
 $ban$;
BEGIN
 IF strpos(release_body,ban_write)>0 THEN
  RETURN;
 END IF;
 IF strpos(release_body,slot_release)=0 THEN
  RAISE EXCEPTION 'house eviction ban requires the existing personal slot release';
 END IF;
 EXECUTE replace(release_body,slot_release,ban_write||slot_release);
END;
$migration$;

-- Eviction uses the same fenced release receipt as voluntary move-out.
-- Released dispositions remain as history and must not suppress a new eviction.
DO $proof$
DECLARE
 acl_body TEXT := pg_get_functiondef('game_house_management_acl_proven()'::regprocedure);
 rent_body TEXT := pg_get_functiondef('game_house_rent_tick(uuid,uuid,numeric,bytea)'::regprocedure);
 personal_causes TEXT := 'd.cause IN(''MOVE_OUT'',''EVICTION'')';
 live_disposition TEXT := 'd.state<>4 AND d.released_at IS NULL)';
BEGIN
 acl_body:=replace(acl_body,'d.cause=''MOVE_OUT''',personal_causes);
 rent_body:=replace(rent_body,'d.state<>4)',live_disposition);
 IF strpos(acl_body,personal_causes)=0 OR
  length(rent_body)-length(replace(rent_body,live_disposition,''))<>2*length(live_disposition) THEN
  RAISE EXCEPTION 'house eviction requires the existing ACL proof and both rent disposition filters';
 END IF;
 EXECUTE acl_body;
 EXECUTE rent_body;
END;
$proof$;
