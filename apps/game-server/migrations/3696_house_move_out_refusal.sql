-- Use the locked disposition decision for both protocol generations. Refusals
-- never insert a native receipt, advance a property revision, or publish audit.
CREATE OR REPLACE FUNCTION game_house_move_out_apply_before_t135(w UUID,h TEXT,c UUID,notice BOOLEAN,due BIGINT,now_ms BIGINT)
 RETURNS JSONB LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE owner_row game_house_ownership; o game_house_dispositions;
BEGIN
 IF w IS NULL OR h IS NULL OR c IS NULL OR notice IS NULL OR now_ms IS NULL THEN RETURN jsonb_build_object('refusal','invalid_request'); END IF;
 SELECT * INTO owner_row FROM game_house_ownership WHERE world_id=w AND house_key=h FOR UPDATE;
 IF NOT FOUND OR game_house_effective_owner(w,h) IS DISTINCT FROM c THEN RETURN jsonb_build_object('refusal','not_house_owner'); END IF;
 SELECT * INTO o FROM game_house_dispositions WHERE world_id=w AND house_key=h AND state<>4 AND released_at IS NULL FOR UPDATE;
 IF notice THEN
  IF FOUND THEN RETURN jsonb_build_object('refusal','move_out_already_pending'); END IF;
  IF due IS NULL OR due::numeric-now_ms NOT BETWEEN 86400000 AND 2592000000
  THEN RETURN jsonb_build_object('refusal','invalid_notice_window'); END IF;
  INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at,owner_guild_id)
   VALUES(w,h,c,owner_row.ownership_revision,1,now_ms,due,owner_row.owner_guild_id) RETURNING * INTO o;
 ELSE
  IF NOT FOUND OR o.state<>1 OR now_ms>=o.due_at OR o.ownership_revision<>owner_row.ownership_revision THEN RETURN jsonb_build_object('refusal','no_cancellable_notice'); END IF;
  UPDATE game_house_dispositions SET state=4,cancelled_at=now_ms WHERE operation_id=o.operation_id RETURNING * INTO o;
 END IF;
 RETURN jsonb_build_object('operation',o.operation_id,'state',o.state,'due',o.due_at,'count',0,'delivered',0);
END $$;

CREATE FUNCTION game_house_move_out_apply_result(w UUID,h TEXT,c UUID,notice BOOLEAN,due BIGINT,now_ms BIGINT)
 RETURNS JSONB LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE result JSONB;
BEGIN
 IF EXISTS(SELECT 1 FROM game_house_sale_offers WHERE world_id=w AND house_key=h AND state IN(1,2))
 THEN RETURN jsonb_build_object('refusal','house_sale_pending'); END IF;
 result:=game_house_move_out_apply_before_t135(w,h,c,notice,due,now_ms);
 IF NOT result ? 'refusal' THEN
  UPDATE game_house_properties SET revision=revision+1 WHERE world_id=w AND house_key=h;
 END IF;
 RETURN result;
END $$;

CREATE OR REPLACE FUNCTION game_house_move_out_apply(w UUID,h TEXT,c UUID,notice BOOLEAN,due BIGINT,now_ms BIGINT)
 RETURNS JSONB LANGUAGE sql SECURITY DEFINER AS $$
 SELECT CASE WHEN NOT result ? 'refusal' THEN result END
 FROM game_house_move_out_apply_result(w,h,c,notice,due,now_ms) AS result
$$;

-- The detailed modes are part of the same secured port. Mode selection stays
-- outside the JSON binding, so existing Channel receipts replay byte-for-byte.
CREATE OR REPLACE FUNCTION game_house_move_out_port(mode TEXT,p JSONB,n UUID,nr NUMERIC,secret BYTEA)
 RETURNS JSONB LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE w UUID; ch UUID; named_house BOOLEAN; detailed BOOLEAN; o game_house_dispositions; prior game_house_disposition_commands;
 c UUID; sid UUID; cid NUMERIC; a INT; due BIGINT; now_ms BIGINT; result JSONB; binding BYTEA;
 ids JSONB; step INT; moved INT; cur game_house_disposition_job_cursors; last_row RECORD;
BEGIN
 detailed:=mode IN('command_detailed','query_detailed');
 IF detailed THEN mode:=split_part(mode,'_',1); END IF;
 IF mode NOT IN('command','query','candidates','advance','audit_snapshot','audit_insert','release') OR p IS NULL OR jsonb_typeof(p)<>'object'
  OR octet_length(p::text)>(CASE WHEN mode='audit_insert' THEN 300000 ELSE 2048 END)
  OR NOT p ?& ARRAY['world','channel','generation']
  OR EXISTS(SELECT 1 FROM jsonb_object_keys(p) k WHERE k NOT IN('world','channel','generation','house','session','character','command','connection','lease','action','due','operation','event','now','envelope','instance')) THEN
  RAISE EXCEPTION 'house disposition ingress refused' USING ERRCODE='23514'; END IF;
 IF game_node_prove_current_incarnation(n,nr,secret) IS DISTINCT FROM TRUE THEN
  IF detailed THEN RETURN jsonb_build_object('refusal','authority_changed'); END IF;
  RAISE EXCEPTION 'house disposition ingress refused' USING ERRCODE='23514';
 END IF;
 w:=(p->>'world')::uuid;ch:=(p->>'channel')::uuid;
 named_house:=p->>'instance' IS NOT NULL;
 IF mode='command' THEN
  sid:=(p->>'session')::uuid;cid:=(p->>'command')::numeric;binding:=convert_to(p::text,'UTF8');
  IF sid IS NULL OR cid IS NULL OR cid NOT BETWEEN 1 AND 18446744073709551615 THEN RAISE EXCEPTION 'invalid command' USING ERRCODE='23514'; END IF;
  PERFORM pg_advisory_xact_lock(hashtextextended(sid::text||':'||cid::text,178));
  SELECT * INTO prior FROM game_house_disposition_commands WHERE game_session_id=sid AND command_id=cid;
  IF FOUND THEN
   IF prior.binding<>binding THEN
    IF detailed THEN RETURN jsonb_build_object('refusal','replay_conflict'); END IF;
    RETURN jsonb_build_object('conflict',TRUE);
   END IF;
   RETURN prior.outcome;
  END IF;
 END IF;
 -- Legacy actor entrances and World jobs keep their Channel-only scope.
 IF (named_house AND NOT (detailed OR mode IN('audit_snapshot','audit_insert')))
    OR NOT game_house_sale_scope_current(p,n,nr) THEN
  RETURN CASE WHEN detailed THEN jsonb_build_object('refusal','authority_changed') END;
 END IF;
 IF mode IN('command','query') THEN
  sid:=(p->>'session')::uuid;c:=(p->>'character')::uuid;
  -- The named-House scope guard above already locks the attached session,
  -- matching Character/Account guards and exact live named assignment.
  IF NOT named_house AND NOT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s JOIN game_character_roots r USING(character_id)
    JOIN game_durability_admission_character_guards cg ON cg.character_id=r.character_id
    JOIN game_durability_admission_account_guards ag ON ag.account_id=r.account_id
    WHERE s.game_session_id=sid AND s.character_id=c AND s.account_id=r.account_id AND s.world_id=w AND r.world_id=w AND r.lifecycle=1
     AND s.runtime_scope_kind=1 AND s.runtime_scope_world_id=w AND s.runtime_scope_channel_id=ch
     AND s.runtime_scope_instance_id IS NULL AND s.runtime_scope_house_key IS NULL
     AND s.current_generation=(p->>'connection')::numeric AND s.character_lease_generation=(p->>'lease')::numeric
     AND s.scope_ownership_generation=(p->>'generation')::numeric AND s.session_state IN(1,2)
     AND cg.eligible AND cg.account_id=r.account_id AND cg.world_id=w AND cg.lease_generation=s.character_lease_generation
     AND cg.holder_game_session_id=sid AND ag.presence_character_id=c AND ag.holder_game_session_id=sid
     FOR SHARE OF s,r,cg,ag) THEN
   RETURN CASE WHEN detailed THEN jsonb_build_object('refusal','authority_changed') END;
  END IF;
  -- Root before property. Query pins ownership too, preventing a concurrent owner change
  -- between its authorization decision and private projection.
  PERFORM 1 FROM game_character_roots WHERE character_id=c FOR UPDATE;
  PERFORM 1 FROM game_guilds g JOIN game_house_properties hp ON hp.owner_guild_id=g.guild_id WHERE hp.world_id=w AND hp.house_key=p->>'house' FOR SHARE OF g;
  PERFORM 1 FROM game_house_ownership WHERE world_id=w AND house_key=p->>'house' AND game_house_effective_owner(world_id,house_key)=c FOR UPDATE;
  IF NOT FOUND THEN RETURN CASE WHEN detailed THEN jsonb_build_object('refusal','not_house_owner') END; END IF;
  IF mode='query' THEN
   IF (p->>'action')::int IS DISTINCT FROM 0 OR (p->>'due')::bigint IS DISTINCT FROM 0
   THEN RETURN CASE WHEN detailed THEN jsonb_build_object('refusal','invalid_request') END; END IF;
   SELECT * INTO o FROM game_house_dispositions WHERE world_id=w AND house_key=p->>'house'
    ORDER BY (state<>4) DESC,noticed_at DESC,operation_id DESC LIMIT 1;
   IF NOT FOUND THEN RETURN jsonb_build_object('state',0); END IF;
   RETURN jsonb_build_object('operation',o.operation_id,'state',o.state,'due',o.due_at,'count',coalesce(o.census_count,0),
    'delivered',(SELECT count(*) FROM game_house_disposition_steps WHERE operation_id=o.operation_id));
  END IF;
  a:=(p->>'action')::int;due:=(p->>'due')::bigint;
  IF a IS NULL OR a NOT IN(1,2) OR due IS NULL OR (a=2 AND due<>0)
  THEN RETURN CASE WHEN detailed THEN jsonb_build_object('refusal','invalid_request') END; END IF;
  now_ms:=game_house_calendar_milliseconds(clock_timestamp());
  result:=game_house_move_out_apply_result(w,p->>'house',c,a=1,CASE WHEN a=1 THEN due END,now_ms);
  IF result ? 'refusal' THEN RETURN CASE WHEN detailed THEN result END; END IF;
  result:=result||jsonb_build_object('now',now_ms,'new',FALSE);
  INSERT INTO game_house_disposition_commands VALUES(sid,cid,binding,(result->>'operation')::uuid,result);
  RETURN result||jsonb_build_object('new',TRUE);
 ELSIF mode='candidates' THEN
  INSERT INTO game_house_disposition_job_cursors(world_id) VALUES(w) ON CONFLICT DO NOTHING;
  SELECT * INTO cur FROM game_house_disposition_job_cursors WHERE world_id=w FOR UPDATE;
  SELECT coalesce(jsonb_agg(operation_id ORDER BY due_at,operation_id),'[]'::jsonb) INTO ids FROM (
   SELECT operation_id,due_at FROM game_house_dispositions WHERE world_id=w AND state IN(1,2)
    AND due_at<=game_house_calendar_milliseconds(statement_timestamp())
    AND (cur.last_operation IS NULL OR (due_at,operation_id)>(cur.last_due,cur.last_operation))
    ORDER BY due_at,operation_id LIMIT 100) candidates;
  IF jsonb_array_length(ids)=0 AND cur.last_operation IS NOT NULL THEN
   SELECT coalesce(jsonb_agg(operation_id ORDER BY due_at,operation_id),'[]'::jsonb) INTO ids FROM (
    SELECT operation_id,due_at FROM game_house_dispositions WHERE world_id=w AND state IN(1,2)
     AND due_at<=game_house_calendar_milliseconds(statement_timestamp()) ORDER BY due_at,operation_id LIMIT 100) wrapped;
  END IF;
  IF jsonb_array_length(ids)=0 THEN UPDATE game_house_disposition_job_cursors SET last_due=NULL,last_operation=NULL WHERE world_id=w;
  ELSE
   SELECT due_at,operation_id INTO last_row FROM game_house_dispositions WHERE operation_id=(ids->>-1)::uuid;
   UPDATE game_house_disposition_job_cursors SET last_due=last_row.due_at,last_operation=last_row.operation_id WHERE world_id=w;
  END IF;
  RETURN ids;
 END IF;
 SELECT * INTO o FROM game_house_dispositions WHERE world_id=w AND operation_id=(p->>'operation')::uuid;
 IF NOT FOUND THEN RETURN NULL; END IF;
 IF mode='release' THEN RETURN game_house_sale_finish(o.operation_id,n,nr); END IF;
 IF mode='advance' THEN
  PERFORM game_house_sale_prelock(o.operation_id);
  step:=CASE WHEN o.state=1 THEN 0 ELSE (SELECT coalesce(max(step_number),0)+1 FROM game_house_disposition_steps WHERE operation_id=o.operation_id) END;
  moved:=game_house_disposition_advance(o.operation_id,2000,100,step);
  SELECT * INTO o FROM game_house_dispositions WHERE operation_id=o.operation_id;
  RETURN to_jsonb(moved<>0);
 END IF;
 IF o.written_xact_id<>pg_current_xact_id() AND NOT EXISTS(SELECT 1 FROM game_house_disposition_steps WHERE operation_id=o.operation_id AND written_xact_id=pg_current_xact_id()) THEN
  RAISE EXCEPTION 'audit requires own physical disposition mutation' USING ERRCODE='23514'; END IF;
 IF mode='audit_snapshot' THEN
  RETURN jsonb_build_object('operation',o.operation_id,'world',w,'house',o.house_key,'owner',o.owner_character_id,
   'state',o.state,'due',o.due_at,'count',coalesce(o.census_count,0),'digest',encode(o.census_digest,'hex'),'event',game_character_uuid_v7(),
   'now',game_house_calendar_milliseconds(clock_timestamp()),'transfers',
   (SELECT coalesce(jsonb_agg(jsonb_build_object('item',item_instance_id,'recipient',reclaim_subject,'ordinal',ordinal::text) ORDER BY item_instance_id),'[]'::jsonb)
    FROM (SELECT * FROM game_house_disposition_steps WHERE operation_id=o.operation_id AND written_xact_id=pg_current_xact_id() ORDER BY item_instance_id LIMIT 101) batch));
 END IF;
 IF mode='audit_insert' THEN
  INSERT INTO game_house_disposition_audit_outbox(event_id,operation_id,envelope,occurred_at,expires_at,envelope_sha256)
   VALUES((p->>'event')::uuid,o.operation_id,decode(p->>'envelope','hex'),(p->>'now')::bigint,(p->>'now')::bigint+2592000000,sha256(decode(p->>'envelope','hex')));
  RETURN 'true'::jsonb;
 END IF;
 RAISE EXCEPTION 'unknown house disposition ingress' USING ERRCODE='23514';
END $$;


DO $$ DECLARE target REGPROCEDURE; BEGIN
 FOREACH target IN ARRAY ARRAY[
  'game_house_move_out_apply_before_t135(UUID,TEXT,UUID,BOOLEAN,BIGINT,BIGINT)'::regprocedure,
  'game_house_move_out_apply_result(UUID,TEXT,UUID,BOOLEAN,BIGINT,BIGINT)'::regprocedure,
  'game_house_move_out_apply(UUID,TEXT,UUID,BOOLEAN,BIGINT,BIGINT)'::regprocedure,
  'game_house_move_out_port(TEXT,JSONB,UUID,NUMERIC,BYTEA)'::regprocedure
 ] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',target,current_schema());
 END LOOP;
END $$;
REVOKE ALL ON FUNCTION
 game_house_move_out_apply_before_t135(UUID,TEXT,UUID,BOOLEAN,BIGINT,BIGINT),
 game_house_move_out_apply_result(UUID,TEXT,UUID,BOOLEAN,BIGINT,BIGINT),
 game_house_move_out_apply(UUID,TEXT,UUID,BOOLEAN,BIGINT,BIGINT)
 FROM PUBLIC,oteryn_game_runtime,oteryn_game_control;
REVOKE ALL ON FUNCTION game_house_move_out_port(TEXT,JSONB,UUID,NUMERIC,BYTEA)
 FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_move_out_port(TEXT,JSONB,UUID,NUMERIC,BYTEA)
 TO oteryn_game_runtime;
