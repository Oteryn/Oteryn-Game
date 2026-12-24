-- G-11 progress journal: capture of login, skill, quest, skull and granted-achievement facts.
--
-- Each record is written in the transaction of the fact's owner by a deferred constraint
-- trigger, so a gameplay action makes no extra round trip and sees the state it commits. Capture
-- is off: it needs a family in `families` and the running journal worker, whose maintenance pass
-- is the only place that expires the payloads.
--
-- A failed capture never refuses its owner. It is counted in `game_journal_progress_gaps`, and
-- the stream then no longer holds every fact, so it must not be declared complete. Nothing here
-- enumerates a baseline, sends a record or writes a watermark.
CREATE TABLE game_journal_progress_settings (
 singleton BOOLEAN PRIMARY KEY DEFAULT true CHECK(singleton),
 families TEXT[] NOT NULL DEFAULT '{}'
  CHECK(families <@ ARRAY['game_login','skill_history','quest','skull','achievement'] AND array_position(families,NULL) IS NULL)
);
INSERT INTO game_journal_progress_settings DEFAULT VALUES;

CREATE TABLE game_journal_progress_streams (
 stream_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 source_authority TEXT NOT NULL,
 account_id UUID NOT NULL,
 projection_epoch NUMERIC(20,0) NOT NULL CHECK(projection_epoch BETWEEN 1 AND 18446744073709551615),
 recovery_generation NUMERIC(20,0) NOT NULL CHECK(recovery_generation BETWEEN 1 AND 18446744073709551615),
 family TEXT NOT NULL,
 next_revision NUMERIC(20,0) NOT NULL DEFAULT 1 CHECK(next_revision BETWEEN 1 AND 18446744073709551616),
 retained_floor NUMERIC(20,0) NOT NULL DEFAULT 0 CHECK(retained_floor>=0 AND retained_floor<next_revision),
 captured_since TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
 UNIQUE(source_authority,account_id,projection_epoch,recovery_generation,family)
);
CREATE TABLE game_journal_progress_outbox (
 stream_id BIGINT NOT NULL REFERENCES game_journal_progress_streams(stream_id),
 source_revision NUMERIC(20,0) NOT NULL CHECK(source_revision BETWEEN 1 AND 18446744073709551615),
 record_id UUID NOT NULL UNIQUE,
 account_id UUID NOT NULL,
 -- NULL for a record of the Account alone.
 character_id UUID,
 export_bytes BYTEA CHECK(octet_length(export_bytes) BETWEEN 1 AND 262144),
 export_sha256 BYTEA NOT NULL CHECK(octet_length(export_sha256)=32),
 created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
 erased_at TIMESTAMPTZ,
 CHECK((export_bytes IS NULL)=(erased_at IS NOT NULL)),
 PRIMARY KEY(stream_id,source_revision)
);
CREATE INDEX game_journal_progress_expiry ON game_journal_progress_outbox(created_at) WHERE export_bytes IS NOT NULL;
CREATE INDEX game_journal_progress_tombstones ON game_journal_progress_outbox(erased_at) WHERE erased_at IS NOT NULL;
CREATE INDEX game_journal_progress_subject ON game_journal_progress_outbox(account_id,character_id) WHERE export_bytes IS NOT NULL;

-- One login spans every session of its admission: an activity, a house or their return opens a
-- new session under the same fresh admission.
CREATE TABLE game_journal_open_logins (
 admission_key BYTEA PRIMARY KEY,
 login_event_id UUID NOT NULL UNIQUE,
 account_id UUID NOT NULL,
 entered_at_unix_ms BIGINT NOT NULL CHECK(entered_at_unix_ms>=0),
 recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX game_journal_open_login_account ON game_journal_open_logins(account_id);
CREATE INDEX game_journal_open_login_age ON game_journal_open_logins(recorded_at);
CREATE TABLE game_journal_progress_gaps (
 gap_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 family TEXT NOT NULL,
 account_id UUID,
 character_id UUID,
 reason TEXT NOT NULL CHECK(reason ~ '^[0-9A-Z]{5}$'),
 recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX game_journal_progress_gap_age ON game_journal_progress_gaps(recorded_at);

REVOKE ALL ON game_journal_progress_settings,game_journal_progress_streams,game_journal_progress_outbox,
 game_journal_open_logins,game_journal_progress_gaps FROM PUBLIC;
GRANT SELECT ON game_journal_progress_settings,game_journal_progress_streams,game_journal_progress_outbox,
 game_journal_progress_gaps TO oteryn_game_runtime,oteryn_game_control;
GRANT UPDATE(families) ON game_journal_progress_settings TO oteryn_game_control;

-- The source authority of an active family, else NULL.
CREATE FUNCTION game_journal_progress_source(p_family TEXT) RETURNS TEXT
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public AS $$
 SELECT e.source_authority FROM public.game_journal_progress_settings p
 JOIN public.game_journal_export_settings e ON e.singleton AND e.game_journal_items_export_enabled
 WHERE p.singleton AND p_family=ANY(p.families)
$$;
REVOKE ALL ON FUNCTION game_journal_progress_source(TEXT) FROM PUBLIC;

-- Writes one record with its immutable canonical bytes. `p_character` NULL is the Account form.
-- The member order is the wire order of PublishGameJournalProgressV1.
CREATE FUNCTION game_journal_progress_enqueue(
 p_source TEXT,p_family TEXT,p_account UUID,p_character UUID,p_world UUID,
 p_projection NUMERIC,p_character_revision NUMERIC,p_entity TEXT,p_occurred_ms BIGINT,p_payload TEXT
) RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE
 v_epoch NUMERIC; v_recovery NUMERIC; v_stream BIGINT; v_revision NUMERIC; v_record UUID:=uuidv7(); v_bytes BYTEA;
BEGIN
 IF public.game_journal_deleted(p_account,p_character) THEN RETURN; END IF;
 SELECT projection_epoch INTO STRICT v_epoch FROM public.game_character_account_projection_epoch WHERE epoch_scope=1;
 SELECT recovery_generation INTO STRICT v_recovery FROM public.game_character_recovery_admissions
  ORDER BY recovery_generation DESC LIMIT 1;
 INSERT INTO public.game_journal_progress_streams AS s
  (source_authority,account_id,projection_epoch,recovery_generation,family,next_revision)
 VALUES(p_source,p_account,v_epoch,v_recovery,p_family,2)
 ON CONFLICT(source_authority,account_id,projection_epoch,recovery_generation,family)
  DO UPDATE SET next_revision=s.next_revision+1
 RETURNING s.stream_id,s.next_revision-1 INTO v_stream,v_revision;
 v_bytes:=convert_to(concat(
  '{"contract_version":1,"operation":"PublishGameJournalProgressV1","source_authority":',to_json(p_source),
  ',"account_id":"',p_account,
  '","character_id":',coalesce(to_json(p_character)::text,'null'),
  ',"world_id":',coalesce(to_json(p_world)::text,'null'),
  ',"projection_revision":',coalesce(to_json(p_projection::text)::text,'null'),
  ',"projection_epoch":"',v_epoch,
  '","recovery_generation":"',v_recovery,
  '","family":"',p_family,
  '","source_revision":"',v_revision,
  '","record_id":"',v_record,
  '","entity_key":',to_json(p_entity),
  ',"character_revision":',coalesce(to_json(p_character_revision::text)::text,'null'),
  ',"occurred_at_unix_ms":"',p_occurred_ms,
  '","record_kind":"UPSERT","payload":',p_payload,'}'),'UTF8');
 INSERT INTO public.game_journal_progress_outbox(stream_id,source_revision,record_id,account_id,character_id,export_bytes,export_sha256)
 VALUES(v_stream,v_revision,v_record,p_account,p_character,v_bytes,sha256(v_bytes));
END $$;
REVOKE ALL ON FUNCTION game_journal_progress_enqueue(TEXT,TEXT,UUID,UUID,UUID,NUMERIC,NUMERIC,TEXT,BIGINT,TEXT) FROM PUBLIC;

-- The Character form: Account, World and ownership revision are those the transaction commits.
CREATE FUNCTION game_journal_progress_character(
 p_source TEXT,p_family TEXT,p_character UUID,p_projection NUMERIC,p_character_revision NUMERIC,
 p_entity TEXT,p_occurred_ms BIGINT,p_payload TEXT
) RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE r RECORD;
BEGIN
 SELECT c.account_id,c.world_id,c.character_revision,p.projection_revision INTO STRICT r
 FROM public.game_character_roots c JOIN public.game_character_account_projections p USING(account_id)
 WHERE c.character_id=p_character;
 PERFORM public.game_journal_progress_enqueue(p_source,p_family,r.account_id,p_character,r.world_id,
  coalesce(p_projection,r.projection_revision),coalesce(p_character_revision,r.character_revision),
  p_entity,p_occurred_ms,p_payload);
END $$;
REVOKE ALL ON FUNCTION game_journal_progress_character(TEXT,TEXT,UUID,NUMERIC,NUMERIC,TEXT,BIGINT,TEXT) FROM PUBLIC;

CREATE FUNCTION game_journal_progress_gap(p_family TEXT,p_account UUID,p_character UUID,p_state TEXT) RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
 RAISE WARNING 'journal % capture failed with SQLSTATE %',p_family,p_state;
 INSERT INTO public.game_journal_progress_gaps(family,account_id,character_id,reason)
 VALUES(p_family,p_account,p_character,p_state);
EXCEPTION WHEN query_canceled OR OTHERS THEN
 RAISE WARNING 'journal % gap was not recorded: SQLSTATE %',p_family,SQLSTATE;
END $$;
REVOKE ALL ON FUNCTION game_journal_progress_gap(TEXT,UUID,UUID,TEXT) FROM PUBLIC;

-- Every capture function waits at most 100 ms for its stream: two transactions of one Account
-- can take two family streams in opposite order.

-- game_login. `security_revoked` or a staff disconnect is REVOKED, the explicit logout and the
-- release of a channel switch are LOGOUT, a session that had already lost control is DISCONNECT
-- (state 1 of a session with a fresh admission, 0823).
CREATE FUNCTION game_journal_capture_login() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public SET lock_timeout='100ms' AS $$
DECLARE
 v_source TEXT; v_key BYTEA; v_login RECORD; v_end BIGINT; v_reason TEXT;
BEGIN
 BEGIN
  v_source:=public.game_journal_progress_source('game_login');
  IF v_source IS NULL THEN RETURN NULL; END IF;
  v_key:=coalesce(NEW.fresh_replay_key,NEW.initial_fresh_replay_key);
  IF TG_OP='INSERT' THEN
   IF public.game_journal_deleted(NEW.account_id,NEW.character_id) THEN RETURN NULL; END IF;
   INSERT INTO public.game_journal_open_logins(admission_key,login_event_id,account_id,entered_at_unix_ms)
   VALUES(v_key,uuidv7(),NEW.account_id,
    coalesce(NEW.training_created_at_us/1000,floor(extract(epoch FROM clock_timestamp())*1000)::bigint))
   RETURNING * INTO v_login;
  ELSE
   IF EXISTS(SELECT 1 FROM public.game_durability_reconnect_sessions s WHERE s.character_id=NEW.character_id
    AND s.session_state IN(1,2) AND coalesce(s.fresh_replay_key,s.initial_fresh_replay_key)=v_key) THEN RETURN NULL; END IF;
   -- No open row: the login began before capture did. Its start is not invented.
   DELETE FROM public.game_journal_open_logins WHERE admission_key=v_key RETURNING * INTO v_login;
   IF NOT FOUND THEN RETURN NULL; END IF;
   SELECT e.ended_at_us/1000 INTO v_end FROM public.game_character_session_ends e WHERE e.game_session_id=NEW.game_session_id;
   v_end:=greatest(coalesce(v_end,floor(extract(epoch FROM clock_timestamp())*1000)::bigint),v_login.entered_at_unix_ms);
   v_reason:=CASE
    WHEN NEW.security_revoked OR EXISTS(SELECT 1 FROM public.game_staff_disconnects d WHERE d.game_session_id=NEW.game_session_id) THEN 'REVOKED'
    WHEN NEW.boss_achievement_explicit_logout OR EXISTS(SELECT 1 FROM public.game_session_releases r
     WHERE r.game_session_id=NEW.game_session_id AND r.released_by=2) THEN 'LOGOUT'
    WHEN OLD.session_state=1 THEN 'DISCONNECT'
    ELSE 'UNKNOWN' END;
  END IF;
  PERFORM public.game_journal_progress_enqueue(v_source,'game_login',v_login.account_id,NULL,NULL,NULL,NULL,
   v_login.login_event_id::text,coalesce(v_end,v_login.entered_at_unix_ms),
   concat('{"login_event_id":"',v_login.login_event_id,'","entered_at":"',v_login.entered_at_unix_ms,
    '","left_at":',coalesce(to_json(v_end::text)::text,'null'),',"end_reason":',coalesce(to_json(v_reason)::text,'null'),'}'));
 EXCEPTION WHEN query_canceled OR OTHERS THEN
  PERFORM public.game_journal_progress_gap('game_login',NEW.account_id,NULL,SQLSTATE);
 END;
 RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_journal_capture_login() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_journal_login_opened AFTER INSERT ON game_durability_reconnect_sessions
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN(NEW.fresh_replay_key IS NOT NULL)
 EXECUTE FUNCTION game_journal_capture_login();
CREATE CONSTRAINT TRIGGER game_journal_login_closed AFTER UPDATE ON game_durability_reconnect_sessions
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
 WHEN(OLD.session_state<>3 AND NEW.session_state=3 AND coalesce(NEW.fresh_replay_key,NEW.initial_fresh_replay_key) IS NOT NULL)
 EXECUTE FUNCTION game_journal_capture_login();

-- skill_history: the changed skills of one build or death receipt.
CREATE FUNCTION game_journal_capture_skills() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public SET lock_timeout='100ms' AS $$
DECLARE v_source TEXT; n JSONB; v_id TEXT; v_cause TEXT; v_skills TEXT;
BEGIN
 BEGIN
  v_source:=public.game_journal_progress_source('skill_history');
  IF v_source IS NULL THEN RETURN NULL; END IF;
  n:=to_jsonb(NEW);
  v_id:=coalesce(n->>'build_occurrence_id',n->>'death_occurrence_id');
  v_cause:=coalesce(n->>'cause','death');
  SELECT string_agg(concat('{"skill":"',k.skill,
    '","level_before":',n->>(k.level||'_before'),',"progress_before":"',n->>(k.progress||'_before'),
    '","level_after":',n->>(k.level||'_after'),',"progress_after":"',n->>(k.progress||'_after'),'"}'),',' ORDER BY k.ord)
   INTO v_skills
  FROM (VALUES(1,'axe','axe_level','axe_tries'),(2,'club','club_level','club_tries'),
   (3,'distance','distance_level','distance_tries'),(4,'fishing','fishing_level','fishing_tries'),
   (5,'fist','fist_level','fist_tries'),(6,'magic','magic_level','mana_spent'),
   (7,'shielding','shielding_level','shielding_tries'),(8,'sword','sword_level','sword_tries')) k(ord,skill,level,progress)
  WHERE (n->(k.level||'_before'),n->(k.progress||'_before')) IS DISTINCT FROM (n->(k.level||'_after'),n->(k.progress||'_after'));
  IF v_skills IS NULL THEN RETURN NULL; END IF;
  PERFORM public.game_journal_progress_character(v_source,'skill_history',NEW.character_id,NULL,
   NEW.committed_character_revision,v_id,NEW.committed_at*1000,
   concat('{"build_occurrence_id":"',v_id,'","cause":"',v_cause,'","policy_revision":',to_json(NEW.policy_revision),
    ',"skills":[',v_skills,']}'));
 EXCEPTION WHEN query_canceled OR OTHERS THEN
  PERFORM public.game_journal_progress_gap('skill_history',NULL,NEW.character_id,SQLSTATE);
 END;
 RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_journal_capture_skills() FROM PUBLIC;
-- The other causes (resting stamina, a vocation trial, an Admin correction) have no value in the accepted wire enum.
CREATE CONSTRAINT TRIGGER game_journal_build_skills AFTER INSERT ON game_character_build_receipts
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
 WHEN(NEW.cause IN('training','vocation_choice','promotion','offline_settlement','logout'))
 EXECUTE FUNCTION game_journal_capture_skills();
CREATE CONSTRAINT TRIGGER game_journal_death_skills AFTER INSERT ON game_character_death_receipts
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN(NEW.vocation IS NOT NULL)
 EXECUTE FUNCTION game_journal_capture_skills();

-- quest: the state and tracks the transaction commits; an earlier write of it is skipped.
CREATE FUNCTION game_journal_capture_quest() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public SET lock_timeout='100ms' AS $$
DECLARE v_source TEXT; v_tracks TEXT; v_count BIGINT;
BEGIN
 BEGIN
  v_source:=public.game_journal_progress_source('quest');
  IF v_source IS NULL OR NOT EXISTS(SELECT 1 FROM public.game_character_quest_states q
   WHERE q.character_id=NEW.character_id AND q.quest_key=NEW.quest_key AND q IS NOT DISTINCT FROM NEW) THEN RETURN NULL; END IF;
  SELECT count(*),string_agg(concat('{"track_key":',to_json(t.track_key),',"value":"',t.value,'"}'),',' ORDER BY t.track_key COLLATE "C")
   INTO v_count,v_tracks FROM public.game_character_quest_tracks t
   WHERE t.character_id=NEW.character_id AND t.quest_key=NEW.quest_key;
  IF v_count>256 THEN RAISE EXCEPTION 'quest track bound' USING ERRCODE='54000'; END IF;
  PERFORM public.game_journal_progress_character(v_source,'quest',NEW.character_id,NULL,
   NEW.committed_character_revision,NEW.quest_key,floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
   concat('{"quest_key":',to_json(NEW.quest_key),',"pinned_content_revision":',to_json(NEW.pinned_content_revision),
    ',"definition_hash":"',encode(NEW.definition_hash,'hex'),
    '","completed":',CASE WHEN NEW.completed_character_revision IS NULL THEN 'false' ELSE 'true' END,
    ',"tracks":[',v_tracks,']}'));
 EXCEPTION WHEN query_canceled OR OTHERS THEN
  PERFORM public.game_journal_progress_gap('quest',NULL,NEW.character_id,SQLSTATE);
 END;
 RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_journal_capture_quest() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_journal_quest_changed AFTER INSERT OR UPDATE ON game_character_quest_states
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_journal_capture_quest();

-- skull. The contract maps the envelope's projection_revision to the revision of this table.
CREATE FUNCTION game_journal_capture_skull() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public SET lock_timeout='100ms' AS $$
DECLARE v_source TEXT; p public.game_character_pvp_state;
BEGIN
 BEGIN
  v_source:=public.game_journal_progress_source('skull');
  IF v_source IS NULL THEN RETURN NULL; END IF;
  SELECT * INTO STRICT p FROM public.game_character_pvp_state WHERE character_id=NEW.character_id;
  IF (p.skull,p.skull_until,p.kill_block_until) IS DISTINCT FROM (NEW.skull,NEW.skull_until,NEW.kill_block_until) THEN RETURN NULL; END IF;
  PERFORM public.game_journal_progress_character(v_source,'skull',NEW.character_id,p.revision,NULL,'skull',
   floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
   concat('{"skull":"',(ARRAY['NONE','RED','BLACK'])[p.skull+1],
    '","skull_until_unix_ms":',coalesce(to_json(floor(extract(epoch FROM p.skull_until)*1000)::bigint::text)::text,'null'),
    ',"kill_block_until_unix_ms":',coalesce(to_json(floor(extract(epoch FROM p.kill_block_until)*1000)::bigint::text)::text,'null'),'}'));
 EXCEPTION WHEN query_canceled OR OTHERS THEN
  PERFORM public.game_journal_progress_gap('skull',NULL,NEW.character_id,SQLSTATE);
 END;
 RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_journal_capture_skull() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_journal_skull_set AFTER INSERT ON game_character_pvp_state
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN(NEW.skull<>0 OR NEW.kill_block_until IS NOT NULL)
 EXECUTE FUNCTION game_journal_capture_skull();
CREATE CONSTRAINT TRIGGER game_journal_skull_changed AFTER UPDATE ON game_character_pvp_state
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
 WHEN((OLD.skull,OLD.skull_until,OLD.kill_block_until) IS DISTINCT FROM (NEW.skull,NEW.skull_until,NEW.kill_block_until))
 EXECUTE FUNCTION game_journal_capture_skull();

-- achievement: Account grants only; the earning Character is not sent.
CREATE FUNCTION game_journal_capture_achievement() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public SET lock_timeout='100ms' AS $$
DECLARE v_source TEXT; g RECORD;
BEGIN
 BEGIN
  v_source:=public.game_journal_progress_source('achievement');
  IF v_source IS NULL THEN RETURN NULL; END IF;
  SELECT r.achievement_revision,r.earned_at INTO STRICT g FROM public.game_account_achievement_grant_requests r
   WHERE r.source_kind=NEW.source_kind AND r.source_event_id=NEW.source_event_id AND r.achievement_key=NEW.achievement_key;
  PERFORM public.game_journal_progress_enqueue(v_source,'achievement',NEW.account_id,NULL,NULL,NULL,NULL,
   NEW.achievement_key,g.earned_at,
   concat('{"achievement_key":',to_json(NEW.achievement_key),',"definition_revision":',to_json(g.achievement_revision),
    ',"progress":null,"target":null,"granted_at_unix_ms":"',g.earned_at,'"}'));
 EXCEPTION WHEN query_canceled OR OTHERS THEN
  PERFORM public.game_journal_progress_gap('achievement',NEW.account_id,NULL,SQLSTATE);
 END;
 RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_journal_capture_achievement() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_journal_achievement_granted AFTER INSERT ON game_account_achievements
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_journal_capture_achievement();

-- A transfer to another Account and an Account closure only queue the erasure here; the worker
-- does it. `character_id` NULL covers the whole Account.
CREATE TABLE game_journal_progress_fences (
 account_id UUID NOT NULL,
 character_id UUID,
 UNIQUE NULLS NOT DISTINCT(account_id,character_id)
);
REVOKE ALL ON game_journal_progress_fences FROM PUBLIC;
CREATE FUNCTION game_journal_progress_fence() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
 IF TG_TABLE_NAME='game_character_roots' THEN
  INSERT INTO public.game_journal_progress_fences VALUES(OLD.account_id,OLD.character_id) ON CONFLICT DO NOTHING;
 ELSIF TG_TABLE_NAME='game_account_closures' THEN
  INSERT INTO public.game_journal_progress_fences VALUES(NEW.account_id,NULL) ON CONFLICT DO NOTHING;
 ELSE
  INSERT INTO public.game_journal_progress_fences VALUES(NEW.account_id,NEW.character_id) ON CONFLICT DO NOTHING;
 END IF;
 RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_journal_progress_fence() FROM PUBLIC;
CREATE TRIGGER game_journal_progress_transferred AFTER UPDATE OF account_id ON game_character_roots
 FOR EACH ROW WHEN(OLD.account_id IS DISTINCT FROM NEW.account_id) EXECUTE FUNCTION game_journal_progress_fence();
CREATE TRIGGER game_journal_progress_closed AFTER INSERT OR UPDATE OF state ON game_account_closures
 FOR EACH ROW WHEN(NEW.state<>'CANCELLED') EXECUTE FUNCTION game_journal_progress_fence();
CREATE TRIGGER game_journal_progress_detached AFTER INSERT OR UPDATE OF step ON game_account_closure_members
 FOR EACH ROW EXECUTE FUNCTION game_journal_progress_fence();

-- Payloads live 30 days, less when the Account closed or the Character left it; the content-free
-- row stays 120 days. Each step is bounded, the worker calls again.
CREATE FUNCTION game_journal_progress_fenced(p_account UUID,p_character UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public AS $$
 -- A cancelled closure keeps what is not erased yet.
 SELECT public.game_journal_deleted(p_account,p_character) OR EXISTS(SELECT 1 FROM public.game_character_roots r
  WHERE r.character_id=p_character AND r.account_id<>p_account)
$$;
REVOKE ALL ON FUNCTION game_journal_progress_fenced(UUID,UUID) FROM PUBLIC;
CREATE FUNCTION game_journal_progress_purge() RETURNS INTEGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE n INTEGER;
BEGIN
 WITH due AS (
  (SELECT o.stream_id,o.source_revision FROM public.game_journal_progress_outbox o
   WHERE o.export_bytes IS NOT NULL AND o.created_at<=clock_timestamp()-interval '30 days'
   ORDER BY o.created_at LIMIT 256)
  UNION
  (SELECT o.stream_id,o.source_revision FROM public.game_journal_progress_fences f
   JOIN public.game_journal_progress_outbox o ON o.account_id=f.account_id AND (f.character_id IS NULL OR o.character_id=f.character_id)
   WHERE o.export_bytes IS NOT NULL AND public.game_journal_progress_fenced(f.account_id,f.character_id) LIMIT 256)
 ), locked AS (
  SELECT o.stream_id,o.source_revision FROM public.game_journal_progress_outbox o JOIN due USING(stream_id,source_revision)
  FOR UPDATE OF o SKIP LOCKED
 ), erased AS (
  UPDATE public.game_journal_progress_outbox o SET export_bytes=NULL,erased_at=clock_timestamp()
  FROM locked l WHERE (o.stream_id,o.source_revision)=(l.stream_id,l.source_revision)
  RETURNING o.stream_id,o.source_revision
 ), floors AS (
  UPDATE public.game_journal_progress_streams s SET retained_floor=greatest(s.retained_floor,e.floor)
  FROM (SELECT stream_id,max(source_revision) AS floor FROM erased GROUP BY stream_id) e
  WHERE s.stream_id=e.stream_id RETURNING 1
 ) SELECT count(*) INTO n FROM erased;
 DELETE FROM public.game_journal_progress_fences f WHERE NOT public.game_journal_progress_fenced(f.account_id,f.character_id)
  OR NOT EXISTS(SELECT 1 FROM public.game_journal_progress_outbox o WHERE o.account_id=f.account_id
   AND (f.character_id IS NULL OR o.character_id=f.character_id) AND o.export_bytes IS NOT NULL);
 DELETE FROM public.game_journal_progress_outbox WHERE (stream_id,source_revision) IN(
  SELECT stream_id,source_revision FROM public.game_journal_progress_outbox
  WHERE erased_at<=clock_timestamp()-interval '120 days' ORDER BY erased_at LIMIT 256 FOR UPDATE SKIP LOCKED);
 DELETE FROM public.game_journal_progress_gaps WHERE gap_id IN(
  SELECT gap_id FROM public.game_journal_progress_gaps
  WHERE recorded_at<=clock_timestamp()-interval '120 days' ORDER BY recorded_at LIMIT 256 FOR UPDATE SKIP LOCKED);
 DELETE FROM public.game_journal_open_logins WHERE admission_key IN(
  SELECT admission_key FROM public.game_journal_open_logins l
  WHERE l.recorded_at<=clock_timestamp()-interval '120 days' OR public.game_account_closure_closed(l.account_id)
  ORDER BY l.recorded_at LIMIT 256 FOR UPDATE SKIP LOCKED);
 RETURN n;
END $$;
REVOKE ALL ON FUNCTION game_journal_progress_purge() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_journal_progress_purge() TO oteryn_game_runtime;
