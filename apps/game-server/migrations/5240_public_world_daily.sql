-- G-12: World daily public snapshots, derived from committed source owners.
-- The accepted contract reserves 1410-1419, but this file extends objects that
-- 2834 (closed family list, function wrappers) and 4106 (save calendar) replace.
-- On a new database it must therefore run after both, so it takes the next number.
ALTER TABLE game_public_v2_heads DROP CONSTRAINT game_public_v2_heads_family_check;
ALTER TABLE game_public_v2_heads ADD CONSTRAINT game_public_v2_heads_family_check CHECK(family IN(
 'character_deaths','guild','house','character_online_sessions','world_daily_kills',
 'character_skills','character_achievements','character_equipment','character_outfit','world_daily')) NOT VALID;
ALTER TABLE game_public_v2_heads VALIDATE CONSTRAINT game_public_v2_heads_family_check;

-- The firing writer records the class of the raid definition it fired:
-- 0 unclassified (rows older than this file), 1 never public, 2 fixed calendar.
-- The slot is present only when the planner committed the exact one it served.
ALTER TABLE game_world_raid_firings
 ADD COLUMN public_daily_policy SMALLINT NOT NULL DEFAULT 0 CHECK(public_daily_policy IN(0,1,2)),
 ADD COLUMN public_fixed_slot_ms BIGINT,
 ADD CONSTRAINT game_public_daily_firing_slot CHECK(public_fixed_slot_ms IS NULL
  OR (public_daily_policy=2 AND public_fixed_slot_ms BETWEEN 0 AND fired_at_ms));
GRANT INSERT(public_daily_policy,public_fixed_slot_ms) ON game_world_raid_firings TO oteryn_game_runtime;
CREATE FUNCTION game_public_daily_firing_identity() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
 IF (NEW.public_daily_policy,NEW.public_fixed_slot_ms) IS DISTINCT FROM (OLD.public_daily_policy,OLD.public_fixed_slot_ms) THEN
  RAISE EXCEPTION 'committed public raid classification is immutable' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER public_daily_firing_identity BEFORE UPDATE ON game_world_raid_firings
 FOR EACH ROW EXECUTE FUNCTION game_public_daily_firing_identity();

-- pending_ms holds the family watermark back while a World cannot be described.
CREATE TABLE game_public_world_daily_status (
 world_id UUID PRIMARY KEY,
 withdrawn BOOLEAN NOT NULL DEFAULT false,
 pending_ms BIGINT CHECK(pending_ms>=0)
);
REVOKE ALL ON game_public_world_daily_status FROM PUBLIC;
GRANT SELECT ON game_public_world_daily_status TO oteryn_game_runtime,oteryn_game_control;

-- The next save slot after an epoch starts, under the calendar of that epoch.
-- 4106 kept the calendar identifier and moved the save from 06:00 to 10:00
-- Europe/Berlin; legacy_six_am marks the older epochs. A legacy epoch ended at
-- 06:00 unless the 10:00 calendar took over while it was active, which is the
-- same rule game_server_save_next gives the running reset scheduler.
CREATE FUNCTION game_public_world_daily_until(start_at TIMESTAMPTZ,legacy BOOLEAN,successor_legacy BOOLEAN,calendar_name TEXT,revision NUMERIC)
RETURNS BIGINT LANGUAGE sql STABLE AS $$
 SELECT CASE WHEN calendar_name='TIBIA_SERVER_SAVE_BERLIN_06' AND revision>=1 THEN floor(extract(epoch FROM
  CASE WHEN legacy AND coalesce(successor_legacy,false) THEN game_server_save_at(game_server_save_day(start_at,true)+1,true)
  ELSE game_server_save_next(start_at,game_server_save_day(start_at,legacy)) END))::bigint END
$$;
CREATE FUNCTION game_public_world_daily_key(k TEXT,bound INTEGER) RETURNS BOOLEAN LANGUAGE sql IMMUTABLE AS $$
 SELECT k IS NOT NULL AND octet_length(k) BETWEEN 1 AND bound AND k COLLATE "C" ~ '^[A-Za-z0-9:._/-]+$'
$$;
CREATE FUNCTION game_public_world_daily_wait(w UUID,at_ms BIGINT) RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
 INSERT INTO game_public_world_daily_status VALUES(w,false,greatest(0,at_ms)) ON CONFLICT(world_id) DO UPDATE
 SET withdrawn=false,pending_ms=least(coalesce(game_public_world_daily_status.pending_ms,EXCLUDED.pending_ms),EXCLUDED.pending_ms);
 -- JSON null is an unavailable source, never the explicit [] withdrawal.
 PERFORM game_public_v2_touch('world_daily','',w::text,'null'::jsonb);
END $$;

CREATE FUNCTION game_public_world_daily_capture(w UUID,leaves_scope BOOLEAN DEFAULT false) RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE cur RECORD; prior RECORD; from_s BIGINT; until_s BIGINT; prior_from BIGINT; prior_until BIGINT;
 now_ms BIGINT; floor_s BIGINT; last_start BIGINT; history JSONB:='[]'; raids JSONB; total BIGINT; refused BIGINT;
BEGIN
 -- Epoch before World lock, as operator resync takes them. The sources are read
 -- after serialization, so a concurrent Channel commit cannot be overwritten by
 -- a snapshot that was built before that commit became visible.
 PERFORM 1 FROM game_public_projection_epoch WHERE epoch_scope=1 FOR SHARE;
 PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:public-world-daily:'||w::text,0));
 now_ms:=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
 SELECT e.*,b.creature_key,b.boss_key INTO cur
 FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)
 LEFT JOIN game_world_daily_boosts b USING(world_id,reset_epoch) WHERE a.world_id=w;
 IF NOT FOUND THEN
  -- The active pointer is the exported-World inventory of this family.
  IF leaves_scope OR EXISTS(SELECT 1 FROM game_public_world_daily_status WHERE world_id=w AND withdrawn) THEN
   INSERT INTO game_public_world_daily_status VALUES(w,true,NULL) ON CONFLICT(world_id) DO UPDATE SET withdrawn=true,pending_ms=NULL;
   PERFORM game_public_v2_touch('world_daily','',w::text,'[]');
  ELSE PERFORM game_public_world_daily_wait(w,now_ms); END IF;
  RETURN;
 END IF;
 from_s:=floor(extract(epoch FROM cur.activated_at))::bigint;
 until_s:=game_public_world_daily_until(cur.activated_at,cur.legacy_six_am,NULL,cur.calendar,cur.calendar_revision);
 IF from_s<0 OR from_s>now_ms/1000 OR until_s IS NULL OR until_s<=from_s
 OR NOT game_public_world_daily_key(cur.creature_key,255) OR NOT game_public_world_daily_key(cur.boss_key,255) THEN
  PERFORM game_public_world_daily_wait(w,least(now_ms,greatest(0,from_s)*1000)); RETURN;
 END IF;
 IF now_ms/1000>=until_s THEN PERFORM game_public_world_daily_wait(w,until_s*1000); RETURN; END IF;

 -- The coverage floor is the start of the oldest interval kept without a doubt.
 -- An unknown boost, an overlap (a manual reset inside one save day) or the
 -- bounds end the coverage there; nothing older is claimed.
 floor_s:=from_s; last_start:=from_s;
 FOR prior IN SELECT e.*,b.creature_key,b.boss_key,lead(e.legacy_six_am) OVER(ORDER BY e.reset_epoch) AS successor_legacy
 FROM game_world_reset_epochs e LEFT JOIN game_world_daily_boosts b USING(world_id,reset_epoch)
 WHERE e.world_id=w AND e.reset_epoch<=cur.reset_epoch AND e.activated_at>=cur.activated_at-interval '2592001 seconds'
 ORDER BY e.reset_epoch DESC LIMIT 33 LOOP
  CONTINUE WHEN prior.reset_epoch=cur.reset_epoch;
  prior_from:=floor(extract(epoch FROM prior.activated_at))::bigint;
  prior_until:=game_public_world_daily_until(prior.activated_at,prior.legacy_six_am,prior.successor_legacy,prior.calendar,prior.calendar_revision);
  EXIT WHEN prior_from<greatest(0,from_s-2592000) OR prior_from>=last_start OR prior_until IS NULL
   OR prior_until<=prior_from OR prior_until>last_start
   OR NOT game_public_world_daily_key(prior.creature_key,255) OR NOT game_public_world_daily_key(prior.boss_key,255);
  history:=history||jsonb_build_array(jsonb_build_object('reset_epoch',prior.reset_epoch::text,'effective_from',prior_from::text,
   'effective_until',prior_until::text,'creature_key',prior.creature_key,'boss_key',prior.boss_key));
  floor_s:=prior_from; last_start:=prior_from;
 END LOOP;

 -- Every firing of the interval needs a recorded class. The class is never
 -- inferred from a name, from source_kind or from schedule metadata.
 WITH firing AS (
  SELECT f.raid_key,f.fired_at_ms/1000 AS started,f.state,f.public_daily_policy AS policy,
   CASE WHEN f.public_fixed_slot_ms%1000=0 THEN f.public_fixed_slot_ms/1000 END AS slot
  FROM game_world_raid_firings f
  WHERE f.world_id=w AND f.reset_epoch=cur.reset_epoch AND f.public_daily_policy<>1
 ), checked AS (
  SELECT *,count(*) OVER(PARTITION BY started,raid_key)>1 OR policy=0 OR started<from_s OR started>=until_s
   OR started>now_ms/1000 OR slot<from_s OR NOT game_public_world_daily_key(raid_key,128) AS bad FROM firing
 )
 SELECT count(*),count(*) FILTER(WHERE bad IS TRUE),coalesce(jsonb_agg(jsonb_build_object('raid_key',raid_key,
  'started_at',started::text,'scheduled_at',coalesce(slot::text,'unavailable'),
  'state',CASE state WHEN 1 THEN 'running' WHEN 2 THEN 'done' WHEN 3 THEN 'cancelled' END)
  ORDER BY started,raid_key COLLATE "C") FILTER(WHERE bad IS NOT TRUE),'[]'::jsonb)
 INTO total,refused,raids FROM checked;
 IF refused>0 OR total>256 THEN PERFORM game_public_world_daily_wait(w,from_s*1000); RETURN; END IF;

 PERFORM game_public_v2_touch('world_daily','',w::text,jsonb_build_array(jsonb_build_object(
  'reset_epoch',cur.reset_epoch::text,'effective_from',from_s::text,'effective_until',until_s::text,
  'creature_key',cur.creature_key,'boss_key',cur.boss_key,'history_complete_from',floor_s::text,'history',history,'raids',raids)));
 INSERT INTO game_public_world_daily_status VALUES(w,false,NULL) ON CONFLICT(world_id) DO UPDATE SET withdrawn=false,pending_ms=NULL;
END $$;

CREATE FUNCTION game_public_world_daily_source() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
 IF TG_OP='DELETE' OR (TG_OP='UPDATE' AND NEW.world_id<>OLD.world_id) THEN
  PERFORM game_public_world_daily_capture(OLD.world_id,TG_TABLE_NAME='game_world_reset_active');
 END IF;
 IF TG_OP<>'DELETE' THEN PERFORM game_public_world_daily_capture(NEW.world_id); END IF;
 RETURN NULL;
END $$;
-- Reset epochs are immutable (0148), so the active pointer is the only reset source.
CREATE TRIGGER public_world_daily_boost AFTER INSERT OR UPDATE OR DELETE ON game_world_daily_boosts
 FOR EACH ROW EXECUTE FUNCTION game_public_world_daily_source();
CREATE TRIGGER public_world_daily_reset AFTER INSERT OR UPDATE OR DELETE ON game_world_reset_active
 FOR EACH ROW EXECUTE FUNCTION game_public_world_daily_source();
-- A raid that is never public changes nothing here and takes no lock.
CREATE TRIGGER public_world_daily_raid AFTER INSERT OR UPDATE ON game_world_raid_firings
 FOR EACH ROW WHEN (NEW.public_daily_policy<>1) EXECUTE FUNCTION game_public_world_daily_source();
CREATE INDEX game_public_world_daily_raids ON game_world_raid_firings(world_id,reset_epoch) WHERE public_daily_policy<>1;

ALTER FUNCTION game_public_v2_source_pending(TEXT) RENAME TO game_public_v2_source_pending_before_world_daily;
CREATE FUNCTION game_public_v2_source_pending(f TEXT) RETURNS BIGINT LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT CASE WHEN f<>'world_daily' THEN game_public_v2_source_pending_before_world_daily(f) ELSE (
  SELECT min(p.stamp) FROM (
   SELECT pending_ms AS stamp FROM game_public_world_daily_status
   -- An interval that ended without its reset claims nothing after its end.
   UNION ALL SELECT (h.payload->0->>'effective_until')::bigint*1000 FROM game_public_v2_heads h
   WHERE h.family='world_daily' AND h.payload->0->>'effective_until' IS NOT NULL
    AND (h.payload->0->>'effective_until')::bigint<=floor(extract(epoch FROM statement_timestamp()))::bigint
  ) p) END
$$;
ALTER FUNCTION game_public_v2_ready(TEXT,TEXT,TEXT) RENAME TO game_public_v2_ready_before_world_daily;
CREATE FUNCTION game_public_v2_ready(f TEXT,w TEXT,s TEXT) RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT CASE WHEN f<>'world_daily' THEN game_public_v2_ready_before_world_daily(f,w,s) ELSE EXISTS(
  SELECT 1 FROM game_public_v2_heads h JOIN game_public_world_daily_status q ON q.world_id::text=h.subject
  WHERE h.family=f AND h.world_id=w AND h.subject=s AND q.pending_ms IS NULL
   AND (q.withdrawn AND h.payload='[]'::jsonb
    OR (h.payload->0->>'effective_until')::bigint>floor(extract(epoch FROM statement_timestamp()))::bigint)) END
$$;

ALTER FUNCTION game_public_projection_resync(TEXT,BOOLEAN) RENAME TO game_public_projection_resync_before_world_daily;
CREATE FUNCTION game_public_projection_resync(f TEXT,raise_epoch BOOLEAN) RETURNS BIGINT LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE e BIGINT; w UUID; head RECORD;
BEGIN
 IF f IS NULL OR raise_epoch IS NULL THEN RAISE EXCEPTION 'resync requires family and epoch mode' USING ERRCODE='22004'; END IF;
 IF f='world_daily' THEN
  IF raise_epoch THEN RAISE EXCEPTION 'only all may raise epoch' USING ERRCODE='22023'; END IF;
  SELECT projection_epoch INTO STRICT e FROM game_public_projection_epoch WHERE epoch_scope=1 FOR UPDATE;
 ELSE e:=game_public_projection_resync_before_world_daily(f,raise_epoch); END IF;
 IF f IN('all','world_daily') THEN
  FOR w IN SELECT world_id FROM game_world_reset_active UNION SELECT world_id FROM game_public_world_daily_status ORDER BY 1 LOOP
   PERFORM game_public_world_daily_capture(w);
  END LOOP;
  FOR head IN SELECT h.world_id,h.subject,h.payload FROM game_public_v2_heads h WHERE h.family='world_daily' ORDER BY h.subject LOOP
   PERFORM game_public_v2_force_touch('world_daily',head.world_id,head.subject,head.payload);
  END LOOP;
 END IF;
 RETURN e;
END $$;
DO $$ DECLARE f REGPROCEDURE; BEGIN
 FOR f IN SELECT p.oid::regprocedure FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname=current_schema()
 AND (p.proname IN('game_public_world_daily_until','game_public_world_daily_key','game_public_world_daily_wait','game_public_world_daily_capture',
  'game_public_world_daily_source','game_public_daily_firing_identity','game_public_projection_resync','game_public_v2_ready','game_public_v2_source_pending')) LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',f,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',f);
 END LOOP;
END $$;
GRANT EXECUTE ON FUNCTION game_public_v2_ready(TEXT,TEXT,TEXT),game_public_v2_source_pending(TEXT) TO oteryn_game_runtime,oteryn_game_control;
-- Existing Worlds start described, or held back, from this migration on.
DO $$ DECLARE w UUID; BEGIN
 FOR w IN SELECT world_id FROM game_world_reset_active ORDER BY world_id LOOP PERFORM game_public_world_daily_capture(w); END LOOP;
END $$;
