-- NULL stake identifies wars already present when this migration is applied.
ALTER TABLE game_guild_wars
 ADD COLUMN stake_gold BIGINT CHECK(stake_gold BETWEEN 0 AND 2000000000),
 ADD COLUMN accepted_reset_epoch NUMERIC(20,0),
 DROP CONSTRAINT game_guild_wars_ended_reason_check,
 ADD CHECK(ended_reason IN (1,2,3,4)),
 ADD CHECK(accepted_reset_epoch IS NULL OR (stake_gold IS NOT NULL AND accepted_reset_epoch>=0));

CREATE INDEX game_war_declaring_escrow ON game_guild_wars(declaring_guild) WHERE state<3;
CREATE INDEX game_war_opposing_escrow ON game_guild_wars(opposing_guild) WHERE state<3;
CREATE INDEX game_war_accepted_epoch ON game_guild_wars(world_id,accepted_reset_epoch,war_id) WHERE state=1 AND accepted_reset_epoch IS NOT NULL;

-- War-backed entries belong to the same balance chain as ordinary bank operations.
ALTER TABLE game_guild_bank_entries
 ALTER COLUMN operation_id DROP NOT NULL,
 ADD COLUMN war_id UUID REFERENCES game_guild_wars,
 ADD UNIQUE(war_id,guild_id,kind),
 ADD CHECK((operation_id IS NULL)=(war_id IS NOT NULL));
-- Extend the installed kind/delta checks, including the Guildhall kinds added in 0228.
DO $$ DECLARE c RECORD; BEGIN
 FOR c IN SELECT conname,pg_get_expr(conbin,conrelid) AS expr FROM pg_constraint
  WHERE conrelid='game_guild_bank_entries'::regclass
    AND conname IN ('game_guild_bank_entries_kind_check','game_guild_bank_entries_check1')
 LOOP
  EXECUTE format(
   'ALTER TABLE game_guild_bank_entries DROP CONSTRAINT %I, ADD CONSTRAINT %I CHECK
    (CASE WHEN war_id IS NOT NULL THEN kind IN (''WAR_RESERVE'',''WAR_SETTLE'')
      AND balance_after=balance_before+CASE kind WHEN ''WAR_RESERVE'' THEN -amount ELSE amount END ELSE (%s) END)',
   c.conname,c.conname,c.expr);
 END LOOP;
END $$;

-- The war transition is the only writer of war-backed entries. The normal deferred balance
-- proof still requires the exact same-transaction successor, regardless of entry ownership.
CREATE FUNCTION game_war_entry_owner() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF current_user<>(SELECT pg_catalog.pg_get_userbyid(relowner) FROM pg_catalog.pg_class WHERE oid=TG_RELID) THEN
  RAISE EXCEPTION 'war entry requires the escrow transition';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER game_war_entry_owner BEFORE INSERT ON game_guild_bank_entries
 FOR EACH ROW WHEN (NEW.war_id IS NOT NULL) EXECUTE FUNCTION game_war_entry_owner();

DROP TRIGGER game_guild_bank_entry_proven ON game_guild_bank_entries;
CREATE CONSTRAINT TRIGGER game_guild_bank_entry_proven AFTER INSERT ON game_guild_bank_entries
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.operation_id IS NOT NULL)
 EXECUTE FUNCTION game_guild_bank_entry_proven();
DROP TRIGGER game_guild_bank_entry_operation_proven ON game_guild_bank_entries;
CREATE CONSTRAINT TRIGGER game_guild_bank_entry_operation_proven AFTER INSERT ON game_guild_bank_entries
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.operation_id IS NOT NULL)
 EXECUTE FUNCTION game_guild_bank_operation_proven();

CREATE FUNCTION game_war_fee() RETURNS BIGINT LANGUAGE sql IMMUTABLE AS $$ SELECT 1000::bigint $$;

-- Reserve the maximum credit each guild could receive. This shares the existing
-- Guildhall headroom guard, so later deposits and bids cannot strand a war payout.
CREATE FUNCTION game_war_bank_headroom(g UUID) RETURNS BIGINT LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT (999999999999
  - coalesce((SELECT balance FROM game_guild_bank_balances WHERE guild_id=g),0)
  - coalesce((SELECT sum(escrow_guild_gold) FROM game_house_bids WHERE guild_id=g AND state=1),0)
  - coalesce((SELECT sum(CASE
       WHEN state=2 THEN 2*stake_gold
       WHEN accepted_reset_epoch IS NOT NULL THEN greatest(2*stake_gold,stake_gold+game_war_fee())
       ELSE stake_gold+game_war_fee() END)
     FROM game_guild_wars WHERE stake_gold IS NOT NULL AND state<3
      AND (declaring_guild=g OR (opposing_guild=g AND accepted_reset_epoch IS NOT NULL))),0))::bigint
$$;

CREATE OR REPLACE FUNCTION game_guildhall_custody_proven() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE g UUID; w UUID;
BEGIN
 g:=NEW.guild_id;
 IF g IS NULL THEN RETURN NULL; END IF;
 IF game_war_bank_headroom(g)<0 THEN
  RAISE EXCEPTION 'GUILDHALL_GUILD_HEADROOM' USING ERRCODE='23514'; END IF;
 IF TG_TABLE_NAME='game_house_bids' THEN
  w:=NEW.world_id;
  IF NOT EXISTS(SELECT 1 FROM game_guilds WHERE guild_id=g AND world_id=w)
   OR NOT EXISTS(SELECT 1 FROM game_house_auctions a JOIN game_house_properties p USING(world_id,house_key)
    WHERE a.auction_id=NEW.auction_id AND a.world_id=w AND p.kind='guildhall')
   OR (NEW.state=1 AND EXISTS(SELECT 1 FROM game_house_properties WHERE owner_guild_id=g)) THEN
   RAISE EXCEPTION 'GUILDHALL_CUSTODY_BINDING' USING ERRCODE='23514'; END IF;
 END IF;
 RETURN NULL;
END $$;

CREATE FUNCTION game_war_bank_move(w UUID,g UUID,delta BIGINT) RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE b game_guild_bank_balances; entry UUID; next_balance BIGINT;
BEGIN
 IF delta=0 THEN RETURN; END IF;
 INSERT INTO game_guild_bank_balances(guild_id,balance) VALUES(g,0) ON CONFLICT DO NOTHING;
 SELECT * INTO STRICT b FROM game_guild_bank_balances WHERE guild_id=g FOR UPDATE;
 next_balance:=b.balance+delta;
 IF next_balance<0 THEN
  RAISE EXCEPTION 'insufficient guild war balance' USING ERRCODE='23514',CONSTRAINT='game_war_funds';
 END IF;
 entry:=uuidv7();
 INSERT INTO game_guild_bank_entries(entry_id,war_id,guild_id,ordinal,kind,amount,balance_before,balance_after,previous_entry_id)
  VALUES(entry,w,g,b.ordinal+1,CASE WHEN delta<0 THEN 'WAR_RESERVE' ELSE 'WAR_SETTLE' END,abs(delta),b.balance,next_balance,b.last_entry_id);
 UPDATE game_guild_bank_balances SET balance=next_balance,last_entry_id=entry,ordinal=b.ordinal+1 WHERE guild_id=g;
END $$;

-- The first committed epoch after acceptance starts the duration clock even if
-- the World worker misses a scheduler tick. War rules apply from acceptance.
CREATE FUNCTION game_war_started_at(p_world UUID, p_accepted NUMERIC, p_committed NUMERIC)
RETURNS BIGINT LANGUAGE sql STABLE AS $$
 SELECT floor(extract(epoch FROM activated_at)*1000)::bigint
 FROM game_world_reset_epochs WHERE world_id=p_world AND reset_epoch>p_accepted AND reset_epoch<=p_committed
 ORDER BY reset_epoch LIMIT 1
$$;

CREATE FUNCTION game_war_slots_used(g UUID) RETURNS BIGINT LANGUAGE sql STABLE AS $$
 SELECT count(*) FROM (
  SELECT 1 FROM game_guild_wars
   WHERE state<3 AND (declaring_guild=g OR
    (opposing_guild=g AND (state=2 OR accepted_reset_epoch IS NOT NULL)))
   LIMIT 6
 ) slots
$$;

CREATE FUNCTION game_war_escrow_transition() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
 d BIGINT:=0; o BIGINT:=0; prize BIGINT; fee CONSTANT BIGINT:=game_war_fee();
 at_reset NUMERIC; started BIGINT; disbanding BOOLEAN:=FALSE;
BEGIN
 IF TG_OP='UPDATE' THEN
  IF (NEW.war_id,NEW.world_id,NEW.declaring_guild,NEW.opposing_guild,NEW.stake_gold,NEW.frag_limit,NEW.duration_days)
     IS DISTINCT FROM (OLD.war_id,OLD.world_id,OLD.declaring_guild,OLD.opposing_guild,OLD.stake_gold,OLD.frag_limit,OLD.duration_days) THEN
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
  o:=-(NEW.stake_gold+fee);
 ELSIF TG_OP='UPDATE' AND OLD.state=1 AND NEW.state=2 AND OLD.accepted_reset_epoch IS NOT NULL
    AND NEW.accepted_reset_epoch=OLD.accepted_reset_epoch AND NEW.ended_reason IS NULL THEN
  SELECT reset_epoch INTO at_reset FROM game_world_reset_read_locked(NEW.world_id);
  started:=game_war_started_at(NEW.world_id,OLD.accepted_reset_epoch,at_reset);
  IF started IS NULL OR NEW.started_at IS DISTINCT FROM started
    OR NEW.ends_at IS DISTINCT FROM started+NEW.duration_days::bigint*86400000 THEN RAISE EXCEPTION 'war awaits server save'; END IF;
  -- Materialise the duration clock. The two stakes remain held.
 ELSIF TG_OP='UPDATE' AND OLD.state=1 AND NEW.state=3 AND NEW.ended_reason IN (3,4)
    AND (OLD.accepted_reset_epoch IS NULL OR
         (NOT disbanding AND greatest(OLD.declaring_frags,OLD.opposing_frags)<OLD.frag_limit))
    AND NEW.accepted_reset_epoch IS NOT DISTINCT FROM OLD.accepted_reset_epoch THEN
  d:=NEW.stake_gold+fee;
  IF OLD.accepted_reset_epoch IS NOT NULL THEN o:=d; END IF;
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
   d:=NEW.stake_gold; o:=NEW.stake_gold;
  ELSE
   prize:=NEW.stake_gold*least(NEW.frag_limit,greatest(NEW.declaring_frags,NEW.opposing_frags))/NEW.frag_limit;
   IF NEW.declaring_frags>NEW.opposing_frags THEN
    d:=NEW.stake_gold+prize; o:=NEW.stake_gold-prize;
   ELSE
    d:=NEW.stake_gold-prize; o:=NEW.stake_gold+prize;
   END IF;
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
CREATE TRIGGER game_war_escrow_transition AFTER INSERT OR UPDATE ON game_guild_wars
 FOR EACH ROW EXECUTE FUNCTION game_war_escrow_transition();

CREATE OR REPLACE FUNCTION game_guild_bank_release_ready(g UUID,w UUID) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT game_house_guild_disband_released_proven(g,w) IS TRUE
 AND NOT EXISTS(SELECT 1 FROM pg_class c
  WHERE c.relnamespace=(SELECT relnamespace FROM pg_class WHERE oid='game_guilds'::regclass)
   AND c.relkind IN('r','p') AND (c.relname LIKE 'game_guildhall_%' OR c.relname LIKE 'game_house_guild_%'))
 AND NOT EXISTS(SELECT 1 FROM game_guild_wars
  WHERE stake_gold IS NOT NULL AND state<3
    AND (stake_gold>0 OR (state=1 AND accepted_reset_epoch IS NULL))
    AND g IN (declaring_guild,opposing_guild))
$$;

DO $$ DECLARE sig regprocedure; BEGIN
 FOR sig IN SELECT oid::regprocedure FROM pg_proc WHERE pronamespace=current_schema()::regnamespace
  AND proname IN ('game_war_entry_owner','game_war_fee','game_war_bank_headroom','game_war_bank_move','game_war_escrow_transition',
    'game_war_started_at','game_war_slots_used')
 LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',sig,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',sig);
 END LOOP;
 EXECUTE format('ALTER FUNCTION game_guildhall_custody_proven() SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_guild_bank_release_ready(UUID,UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
GRANT EXECUTE ON FUNCTION game_war_bank_headroom(UUID),game_war_started_at(UUID,NUMERIC,NUMERIC) TO oteryn_game_runtime;
