-- An unanswered house offer ends with the ownership it was made for, or at its deadline.
-- Action 8 is that actor-less end: offered (1) to cancelled (3), no gold moved.
DO $migration$
DECLARE c RECORD; dropped INT:=0;
BEGIN
 FOR c IN SELECT conname FROM pg_constraint WHERE conrelid='game_house_sale_events'::regclass AND contype='c'
  AND pg_get_constraintdef(oid) ~ '\maction\M' LOOP
  EXECUTE format('ALTER TABLE game_house_sale_events DROP CONSTRAINT %I',c.conname);
  dropped:=dropped+1;
 END LOOP;
 IF dropped<>3 THEN RAISE EXCEPTION 'house sale events have unknown action rules'; END IF;
END $migration$;
ALTER TABLE game_house_sale_events
 ADD CONSTRAINT game_house_sale_events_action_check CHECK(action BETWEEN 3 AND 8),
 ADD CONSTRAINT game_house_sale_events_actorless_session CHECK((action IN(7,8))=(game_session_id IS NULL)),
 ADD CONSTRAINT game_house_sale_events_actorless_actor CHECK((action IN(7,8))=(actor IS NULL));

-- Property, ownership, then offer: the lock order of game_house_sale_port.
CREATE FUNCTION game_house_sale_retire(offer UUID,n UUID,nr NUMERIC) RETURNS UUID
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE o game_house_sale_offers;changed game_house_sale_offers;p game_house_properties;event UUID;
BEGIN
 SELECT * INTO STRICT o FROM game_house_sale_offers WHERE offer_id=offer;
 SELECT * INTO STRICT p FROM game_house_properties WHERE world_id=o.world_id AND house_key=o.house_key FOR UPDATE;
 PERFORM 1 FROM game_house_ownership WHERE world_id=o.world_id AND house_key=o.house_key FOR UPDATE;
 SELECT * INTO o FROM game_house_sale_offers WHERE offer_id=offer AND state=1 FOR UPDATE;
 IF NOT FOUND THEN RETURN NULL; END IF;
 event:=game_character_uuid_v7();changed:=o;changed.state:=3;changed.last_event:=event;
 INSERT INTO game_house_sale_events VALUES(event,o.offer_id,8,to_jsonb(o),to_jsonb(changed),to_jsonb(p),
  to_jsonb(p)||jsonb_build_object('revision',p.revision+1),NULL,NULL,NULL,n,nr,pg_current_xact_id(),DEFAULT);
 UPDATE game_house_sale_offers SET state=3,last_event=event WHERE offer_id=o.offer_id;
 UPDATE game_house_properties SET revision=revision+1 WHERE world_id=o.world_id AND house_key=o.house_key;
 RETURN event;
END $$;

-- One due offer, or one whose ownership already ended, for each World worker pass.
CREATE FUNCTION game_house_sale_retire_due(w UUID,n UUID,nr NUMERIC,secret BYTEA) RETURNS TEXT
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE offer UUID;
BEGIN
 IF game_node_prove_current_incarnation(n,nr,secret) IS DISTINCT FROM TRUE OR NOT EXISTS(
  SELECT 1 FROM game_runtime_scope_assignments WHERE world_id=w AND scope_kind=1 AND state=1
   AND holder_node_id=n AND holder_registration_revision=nr) THEN
  RAISE EXCEPTION 'house sale retirement ingress refused' USING ERRCODE='23514';
 END IF;
 SELECT s.offer_id INTO offer FROM game_house_sale_offers s JOIN game_house_properties hp USING(world_id,house_key)
  WHERE s.world_id=w AND s.state=1 AND (s.due_at<=game_house_calendar_milliseconds(statement_timestamp())
   OR s.ownership_revision<>hp.ownership_generation) ORDER BY s.due_at,s.offer_id LIMIT 1;
 IF NOT FOUND THEN RETURN NULL; END IF;
 PERFORM pg_advisory_xact_lock(hashtextextended(w::text||':house-sales',135));
 RETURN game_house_sale_retire(offer,n,nr)::text;
END $$;

DO $migration$
DECLARE body TEXT; old TEXT; new TEXT; f REGPROCEDURE;
BEGIN
 body:=pg_get_functiondef('game_house_sale_event_proven(uuid)'::regprocedure);
 old:='OR (e.action<>7 AND NOT EXISTS(SELECT 1 FROM game_house_sale_commands c';
 new:='OR (e.action NOT IN(7,8) AND NOT EXISTS(SELECT 1 FROM game_house_sale_commands c';
 IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
  RAISE EXCEPTION 'house sale proof has an unknown command rule'; END IF;
 body:=replace(body,old,new);
 old:=E' ELSE\n  IF old_state<>2 OR o.state<>5 ';
 new:=E' ELSIF e.action=8 THEN\n  IF old_state<>1 OR o.state<>3 OR e.actor IS NOT NULL OR e.game_session_id IS NOT NULL\n'
  ||E'   OR (o.due_at>game_house_calendar_milliseconds(clock_timestamp()) AND p.ownership_generation=o.ownership_revision)\n'
  ||E'  THEN RAISE EXCEPTION ''invalid house offer retirement event'' USING ERRCODE=''23514''; END IF;\n'||old;
 IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
  RAISE EXCEPTION 'house sale proof has an unknown handover arm'; END IF;
 EXECUTE replace(body,old,new);

 body:=pg_get_functiondef('game_house_sale_finish(uuid,uuid,numeric)'::regprocedure);
 old:='  RETURN jsonb_build_object(''changed'',CASE WHEN game_house_disposition_is_personal_move_out(op) THEN game_house_move_out_release(op) ELSE FALSE END);';
 new:='  IF NOT (CASE WHEN game_house_disposition_is_personal_move_out(op) THEN game_house_move_out_release(op) ELSE FALSE END)
  THEN RETURN jsonb_build_object(''changed'',FALSE); END IF;
  SELECT s.* INTO o FROM game_house_sale_offers s JOIN game_house_dispositions d USING(world_id,house_key)
   WHERE d.operation_id=op AND s.state=1;
  RETURN jsonb_build_object(''changed'',TRUE,''event'',
   CASE WHEN o.offer_id IS NOT NULL THEN game_house_sale_retire(o.offer_id,n,nr) END);';
 IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
  RAISE EXCEPTION 'house sale finish has an unknown ordinary release'; END IF;
 EXECUTE replace(body,old,new);

 FOREACH f IN ARRAY ARRAY['game_house_sale_retire(uuid,uuid,numeric)'::regprocedure,
  'game_house_sale_retire_due(uuid,uuid,numeric,bytea)'::regprocedure] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',f,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC,oteryn_game_runtime,oteryn_game_control',f);
 END LOOP;
END $migration$;
GRANT EXECUTE ON FUNCTION game_house_sale_retire_due(uuid,uuid,numeric,bytea) TO oteryn_game_runtime;
