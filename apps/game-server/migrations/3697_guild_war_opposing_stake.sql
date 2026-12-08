-- NULL opposing_stake_gold preserves historical and symmetric escrow terms.
ALTER TABLE game_guild_wars
 ADD COLUMN opposing_stake_gold BIGINT CHECK(opposing_stake_gold BETWEEN 0 AND 2000000000),
 ADD CHECK(opposing_stake_gold IS NULL OR stake_gold IS NOT NULL);
REVOKE ALL ON game_guild_wars FROM PUBLIC;
GRANT SELECT,INSERT,UPDATE ON game_guild_wars TO oteryn_game_runtime;
GRANT SELECT ON game_guild_wars TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_war_bank_headroom(g UUID) RETURNS BIGINT LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT (999999999999
  - coalesce((SELECT balance FROM game_guild_bank_balances WHERE guild_id=g),0)
  - coalesce((SELECT sum(escrow_guild_gold) FROM game_house_bids WHERE guild_id=g AND state=1),0)
  - coalesce((SELECT sum(CASE
       WHEN state=2 THEN stake_gold+coalesce(opposing_stake_gold,stake_gold)
       WHEN accepted_reset_epoch IS NOT NULL THEN greatest(
        stake_gold+coalesce(opposing_stake_gold,stake_gold),
        (CASE WHEN declaring_guild=g THEN stake_gold ELSE coalesce(opposing_stake_gold,stake_gold) END)+game_war_fee())
       ELSE stake_gold+game_war_fee() END)
     FROM game_guild_wars WHERE stake_gold IS NOT NULL AND state<3
      AND (declaring_guild=g OR (opposing_guild=g AND accepted_reset_epoch IS NOT NULL))),0))::bigint
$$;

CREATE OR REPLACE FUNCTION game_war_escrow_transition() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
 d BIGINT:=0; o BIGINT:=0; prize BIGINT; fee CONSTANT BIGINT:=game_war_fee();
 opposing_stake BIGINT:=coalesce(NEW.opposing_stake_gold,NEW.stake_gold);
 at_reset NUMERIC; started BIGINT; disbanding BOOLEAN:=FALSE;
BEGIN
 IF TG_OP='UPDATE' THEN
  IF (NEW.war_id,NEW.world_id,NEW.declaring_guild,NEW.opposing_guild,NEW.stake_gold,NEW.opposing_stake_gold,NEW.frag_limit,NEW.duration_days)
     IS DISTINCT FROM (OLD.war_id,OLD.world_id,OLD.declaring_guild,OLD.opposing_guild,OLD.stake_gold,OLD.opposing_stake_gold,OLD.frag_limit,OLD.duration_days) THEN
   RAISE EXCEPTION 'war terms are immutable';
  END IF;
  IF (NEW.state,NEW.accepted_reset_epoch,NEW.ended_reason) IS NOT DISTINCT FROM
     (OLD.state,OLD.accepted_reset_epoch,OLD.ended_reason) THEN RETURN NEW; END IF;
  IF NEW.stake_gold IS NULL THEN RETURN NEW; END IF;
 ELSIF NEW.stake_gold IS NULL THEN
  -- Historical fixtures retain the pre-escrow format.
  RETURN NEW;
 END IF;

 -- Bank commands take Guild before balance. Acquire both Guilds in UUID order.
 PERFORM 1 FROM game_guilds WHERE guild_id IN (NEW.declaring_guild,NEW.opposing_guild)
  ORDER BY guild_id FOR NO KEY UPDATE;
 IF NEW.state=3 AND NEW.ended_reason=4 THEN
  disbanding:=EXISTS(SELECT 1 FROM game_guilds
    WHERE guild_id IN (NEW.declaring_guild,NEW.opposing_guild) AND state>=3);
 END IF;
 IF TG_OP='INSERT' OR NEW.state<3 THEN
  IF (SELECT count(*) FROM game_guilds WHERE guild_id IN (NEW.declaring_guild,NEW.opposing_guild)
      AND world_id=NEW.world_id AND state=2)<>2 THEN
   RAISE EXCEPTION 'war requires two active guilds' USING ERRCODE='23514',CONSTRAINT='game_war_guilds';
  END IF;
 END IF;

 IF TG_OP='INSERT' AND NEW.state=1 AND NEW.accepted_reset_epoch IS NULL AND NEW.ended_reason IS NULL THEN
  IF game_war_slots_used(NEW.declaring_guild)>5 THEN
   RAISE EXCEPTION 'declaring guild war limit' USING ERRCODE='23514',CONSTRAINT='game_war_slots';
  END IF;
  d:=-(NEW.stake_gold+fee);
 ELSIF TG_OP='UPDATE' AND OLD.state=1 AND OLD.accepted_reset_epoch IS NULL AND NEW.state=1
    AND NEW.accepted_reset_epoch IS NOT NULL AND NEW.ended_reason IS NULL THEN
  SELECT reset_epoch INTO at_reset FROM game_world_reset_read_locked(NEW.world_id);
  IF NEW.accepted_reset_epoch<>coalesce(at_reset,0) THEN RAISE EXCEPTION 'incorrect acceptance epoch'; END IF;
  IF game_war_slots_used(NEW.opposing_guild)>5 THEN
   RAISE EXCEPTION 'opposing guild war limit' USING ERRCODE='23514',CONSTRAINT='game_war_slots';
  END IF;
  o:=-(opposing_stake+fee);
 ELSIF TG_OP='UPDATE' AND OLD.state=1 AND NEW.state=2 AND OLD.accepted_reset_epoch IS NOT NULL
    AND NEW.accepted_reset_epoch=OLD.accepted_reset_epoch AND NEW.ended_reason IS NULL THEN
  SELECT reset_epoch INTO at_reset FROM game_world_reset_read_locked(NEW.world_id);
  started:=game_war_started_at(NEW.world_id,OLD.accepted_reset_epoch,at_reset);
  IF started IS NULL OR NEW.started_at IS DISTINCT FROM started
    OR NEW.ends_at IS DISTINCT FROM started+NEW.duration_days::bigint*86400000 THEN RAISE EXCEPTION 'war awaits server save'; END IF;
  -- Materialise the duration clock. The two stakes remain held.
 ELSIF TG_OP='UPDATE' AND OLD.state=1 AND NEW.state=3 AND NEW.ended_reason IN (3,4)
    AND (OLD.accepted_reset_epoch IS NULL OR
         CASE WHEN disbanding THEN OLD.accepted_reset_epoch>=coalesce(
           (SELECT reset_epoch FROM game_world_reset_read_locked(NEW.world_id)),0)
         ELSE greatest(OLD.declaring_frags,OLD.opposing_frags)<OLD.frag_limit END)
    AND NEW.accepted_reset_epoch IS NOT DISTINCT FROM OLD.accepted_reset_epoch THEN
  d:=NEW.stake_gold+fee;
  IF OLD.accepted_reset_epoch IS NOT NULL THEN o:=opposing_stake+fee; END IF;
 ELSIF TG_OP='UPDATE' AND NEW.state=3 AND NEW.accepted_reset_epoch=OLD.accepted_reset_epoch
    AND ((OLD.state=2 AND NEW.ended_reason IN (1,2))
      OR (OLD.state=1 AND (NEW.ended_reason=1 OR (NEW.ended_reason=4 AND disbanding)))) THEN
  IF (NEW.declaring_frags,NEW.opposing_frags) IS DISTINCT FROM (OLD.declaring_frags,OLD.opposing_frags)
   OR (NEW.ended_reason=1 AND greatest(OLD.declaring_frags,OLD.opposing_frags)<OLD.frag_limit)
   OR (NEW.ended_reason=2 AND (greatest(OLD.declaring_frags,OLD.opposing_frags)>=OLD.frag_limit
      OR OLD.ends_at>floor(extract(epoch FROM transaction_timestamp())*1000)::bigint)) THEN
   RAISE EXCEPTION 'war is not due for settlement';
  END IF;
  IF NEW.declaring_frags=NEW.opposing_frags THEN
   d:=NEW.stake_gold; o:=opposing_stake;
  ELSIF NEW.opposing_stake_gold IS NULL THEN
   -- Wars booked under the original contract keep the original settlement formula.
   prize:=NEW.stake_gold*least(NEW.frag_limit,greatest(NEW.declaring_frags,NEW.opposing_frags))/NEW.frag_limit;
   IF NEW.declaring_frags>NEW.opposing_frags THEN
    d:=NEW.stake_gold+prize; o:=NEW.stake_gold-prize;
   ELSE
    d:=NEW.stake_gold-prize; o:=NEW.stake_gold+prize;
   END IF;
  ELSIF NEW.declaring_frags>NEW.opposing_frags THEN
   prize:=CASE WHEN NEW.ended_reason=2 THEN
     opposing_stake*(NEW.declaring_frags-NEW.opposing_frags)/NEW.declaring_frags
     ELSE opposing_stake END;
   d:=NEW.stake_gold+prize; o:=opposing_stake-prize;
  ELSE
   prize:=CASE WHEN NEW.ended_reason=2 THEN
     NEW.stake_gold*(NEW.opposing_frags-NEW.declaring_frags)/NEW.opposing_frags
     ELSE NEW.stake_gold END;
   d:=NEW.stake_gold-prize; o:=opposing_stake+prize;
  END IF;
 ELSE
  RAISE EXCEPTION 'invalid war escrow transition';
 END IF;

 PERFORM game_war_bank_move(NEW.war_id,NEW.declaring_guild,d);
 PERFORM game_war_bank_move(NEW.war_id,NEW.opposing_guild,o);
 IF game_war_bank_headroom(NEW.declaring_guild)<0 OR game_war_bank_headroom(NEW.opposing_guild)<0 THEN
  RAISE EXCEPTION 'insufficient guild war credit headroom' USING ERRCODE='23514',CONSTRAINT='game_war_funds';
 END IF;
 RETURN NEW;
END $$;
CREATE OR REPLACE FUNCTION game_guild_bank_release_ready(g UUID,w UUID) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT game_house_guild_disband_released_proven(g,w) IS TRUE
 AND NOT EXISTS(SELECT 1 FROM pg_class c
  WHERE c.relnamespace=(SELECT relnamespace FROM pg_class WHERE oid='game_guilds'::regclass)
   AND c.relkind IN('r','p') AND (c.relname LIKE 'game_guildhall_%' OR c.relname LIKE 'game_house_guild_%'))
 AND NOT EXISTS(SELECT 1 FROM game_guild_wars
  WHERE stake_gold IS NOT NULL AND state<3
    AND (stake_gold>0 OR opposing_stake_gold>0 OR (state=1 AND accepted_reset_epoch IS NULL))
    AND g IN (declaring_guild,opposing_guild))
$$;

DO $$ DECLARE sig regprocedure; BEGIN
 FOR sig IN SELECT oid::regprocedure FROM pg_proc WHERE pronamespace=current_schema()::regnamespace
  AND proname IN ('game_war_bank_headroom','game_war_escrow_transition','game_guild_bank_release_ready')
 LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',sig,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',sig);
 END LOOP;
END $$;
GRANT EXECUTE ON FUNCTION game_war_bank_headroom(UUID) TO oteryn_game_runtime;
