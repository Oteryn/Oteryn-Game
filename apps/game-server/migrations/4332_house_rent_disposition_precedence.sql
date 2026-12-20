-- Earlier expired rent supersedes a later pending voluntary departure with auditable receipts.
DROP FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA);

CREATE FUNCTION game_house_rent_tick_for_disposition(w UUID,n UUID,nr NUMERIC,secret BYTEA,target_move_out UUID,OUT changed BOOLEAN,OUT operation TEXT,OUT cancelled_operation TEXT) RETURNS RECORD
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE p game_house_properties; s game_house_rent_state; b game_account_bank_balances; entry UUID; payment UUID; letter UUID; letter_tx UUID; grace_deadline TIMESTAMPTZ; new_grace BOOLEAN; now_ms BIGINT; period INTERVAL; period_label TEXT; competing game_house_dispositions;
BEGIN
 IF game_node_prove_current_incarnation(n,nr,secret) IS DISTINCT FROM TRUE OR NOT EXISTS(
  SELECT 1 FROM game_runtime_scope_assignments WHERE world_id=w AND scope_kind=1 AND state=1
   AND holder_node_id=n AND holder_registration_revision=nr) THEN
  RAISE EXCEPTION 'house rent ingress refused' USING ERRCODE='23514';
 END IF;
 SELECT CASE rent_period WHEN 'daily' THEN interval '1 day' WHEN 'weekly' THEN interval '7 days'
  WHEN 'monthly' THEN interval '30 days' WHEN 'yearly' THEN interval '365 days' END,
  CASE rent_period WHEN 'yearly' THEN 'annual' ELSE rent_period END
  INTO period,period_label FROM game_house_rent_config;
 IF target_move_out IS NULL THEN
 SELECT hp.* INTO p FROM game_house_properties hp
  WHERE hp.world_id=w AND hp.owner_character_id IS NOT NULL
   AND (SELECT lose_after_inactivity_days FROM game_house_rent_config)>0
   AND (SELECT max(ds.training_created_at_us) FROM game_durability_reconnect_sessions ds
        WHERE ds.character_id=hp.owner_character_id) IS NOT NULL
   AND (SELECT max(ds.training_created_at_us) FROM game_durability_reconnect_sessions ds
        WHERE ds.character_id=hp.owner_character_id)
       <=floor(extract(epoch FROM statement_timestamp())*1000000)::bigint
         -(SELECT lose_after_inactivity_days FROM game_house_rent_config)*86400000000::bigint
   AND NOT EXISTS(SELECT 1 FROM game_house_dispositions d WHERE d.world_id=w
        AND d.house_key=hp.house_key AND d.state<>4 AND d.released_at IS NULL)
  ORDER BY hp.house_key LIMIT 1 FOR UPDATE OF hp SKIP LOCKED;
 IF FOUND THEN
  now_ms:=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
  BEGIN
   INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at,cause)
    SELECT w,p.house_key,o.owner_character_id,o.ownership_revision,1,now_ms,now_ms,'EVICTION' FROM game_house_ownership o
     WHERE o.world_id=w AND o.house_key=p.house_key RETURNING operation_id::text INTO operation;
   UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE world_id=w AND runtime_scope_kind=2
    AND runtime_scope_house_key=p.house_key AND session_state IN(1,2);
  EXCEPTION WHEN unique_violation THEN
   operation:=NULL;
  END;
  changed:=TRUE; RETURN;
 END IF;
 IF period IS NULL THEN changed:=FALSE; RETURN; END IF;
 INSERT INTO game_house_rent_state(world_id,house_key,next_rent_at)
  SELECT world_id,house_key,greatest(paid_until,statement_timestamp()) FROM game_house_properties
   WHERE world_id=w AND owner_character_id IS NOT NULL ON CONFLICT DO NOTHING;
 SELECT hp.* INTO p FROM game_house_properties hp JOIN game_house_rent_state rs USING(world_id,house_key)
  WHERE hp.world_id=w AND hp.owner_character_id IS NOT NULL AND hp.paid_until<=statement_timestamp() AND (rs.next_rent_at<=statement_timestamp()
    OR rs.grace_ownership_generation IS DISTINCT FROM hp.ownership_generation)
  ORDER BY rs.next_rent_at,hp.house_key LIMIT 1 FOR UPDATE OF hp,rs SKIP LOCKED;
 ELSE
  IF period IS NULL THEN changed:=FALSE; RETURN; END IF;
  -- The disposition worker must not pass a contended rent decision and freeze
  -- the move-out. Lock only the exact due notice and its current rent tenure.
  SELECT hp.* INTO p FROM game_house_properties hp
   JOIN game_house_rent_state rs USING(world_id,house_key)
   JOIN game_house_dispositions d USING(world_id,house_key)
   WHERE hp.world_id=w AND d.operation_id=target_move_out
    AND d.state=1 AND d.cause='MOVE_OUT' AND d.released_at IS NULL
    AND (d.owner_character_id,d.ownership_revision)=(hp.owner_character_id,hp.ownership_generation)
    AND hp.paid_until<=statement_timestamp() AND hp.rent_gold>0
    AND rs.grace_ownership_generation=hp.ownership_generation
    AND rs.grace_until<to_timestamp(d.due_at::numeric/1000)
    AND d.due_at<=game_house_calendar_milliseconds(statement_timestamp())
    AND NOT EXISTS(SELECT 1 FROM game_house_sale_offers o WHERE o.disposition=d.operation_id AND o.state=2)
   FOR UPDATE OF hp,rs,d NOWAIT;
 END IF;
 IF NOT FOUND THEN changed:=FALSE; RETURN; END IF;
 SELECT * INTO s FROM game_house_rent_state WHERE world_id=w AND house_key=p.house_key FOR UPDATE;
 new_grace:=s.grace_until IS NULL
  OR s.grace_ownership_generation IS DISTINCT FROM p.ownership_generation;
 IF new_grace THEN
  grace_deadline:=p.paid_until+interval '168 hours';
  -- An outage or upgrade must still leave time to read a newly delivered warning.
  IF grace_deadline<=statement_timestamp() THEN
   grace_deadline:=statement_timestamp()+interval '168 hours';
  END IF;
 ELSE
  grace_deadline:=s.grace_until;
 END IF;
 IF target_move_out IS NULL THEN
  SELECT * INTO b FROM game_account_bank_balances WHERE account_id=p.owner_account_id AND world_id=w FOR UPDATE;
 ELSE
  SELECT * INTO b FROM game_account_bank_balances WHERE account_id=p.owner_account_id AND world_id=w FOR UPDATE NOWAIT;
 END IF;
 IF p.rent_gold=0 OR (FOUND AND b.balance>=p.rent_gold) THEN
  IF p.rent_gold>0 THEN
   payment:=game_character_uuid_v7();entry:=game_character_uuid_v7();
   INSERT INTO game_house_rent_payments(payment_id,world_id,house_key,account_id,owner_character_id,amount,bank_entry_id)
    VALUES(payment,w,p.house_key,p.owner_account_id,p.owner_character_id,p.rent_gold,entry);
   INSERT INTO game_account_bank_entries(entry_id,house_rent_payment_id,house_rent_kind,account_id,world_id,kind,amount,balance_before,balance_after,previous_entry_id,acting_character_id)
    VALUES(entry,payment,'HOUSE_RENT',p.owner_account_id,w,NULL,p.rent_gold,b.balance,b.balance-p.rent_gold,b.last_entry_id,p.owner_character_id);
   UPDATE game_account_bank_balances SET balance=b.balance-p.rent_gold,last_entry_id=entry WHERE account_id=p.owner_account_id AND world_id=w;
  END IF;
  UPDATE game_house_properties SET paid_until=greatest(paid_until,statement_timestamp())+period,revision=revision+1 WHERE world_id=w AND house_key=p.house_key;
  UPDATE game_house_rent_state SET warnings=0,grace_until=NULL,grace_ownership_generation=p.ownership_generation,next_rent_at=(SELECT paid_until FROM game_house_properties WHERE world_id=w AND house_key=p.house_key) WHERE world_id=w AND house_key=p.house_key;
  changed:=TRUE; RETURN;
 END IF;
 IF new_grace THEN
  UPDATE game_house_rent_state SET warnings=1,grace_until=grace_deadline,
   grace_ownership_generation=p.ownership_generation,
   next_rent_at=least(statement_timestamp()+interval '24 hours',grace_deadline)
   WHERE world_id=w AND house_key=p.house_key;
  letter:=game_character_uuid_v7();letter_tx:=game_character_uuid_v7();
  INSERT INTO game_house_rent_inbox_letters(letter_id,world_id,house_key,owner_character_id,warning,rent_gold,rent_due_at)
   VALUES(letter,w,p.house_key,p.owner_character_id,1,p.rent_gold,statement_timestamp());
  INSERT INTO game_house_rent_letter_mints VALUES(letter,letter_tx,w,p.owner_character_id);
  INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
   VALUES(letter,w,'Item','oteryn:item.tibia.i3506','definition-r1',1,1,letter_tx);
  INSERT INTO game_item_text_revisions(item_instance_id,last_revision) VALUES(letter,1);
  INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision)
   VALUES(letter,game_house_rent_warning_copy(period_label,interval '1 day',p.rent_gold,
    coalesce(p.display_name,(SELECT c.name FROM game_public_house_catalogue c
     WHERE c.world_id=w AND c.house_key=p.house_key AND c.kind=p.kind)),
    grace_deadline-interval '168 hours',1::smallint,statement_timestamp()),statement_timestamp(),1);
  PERFORM game_character_inbox_deliver(letter,p.owner_character_id,w,'HOUSE_RENT_WARNING',letter::text);
 ELSIF statement_timestamp()<grace_deadline THEN
  UPDATE game_house_rent_state SET next_rent_at=least(statement_timestamp()+interval '24 hours',grace_deadline)
   WHERE world_id=w AND house_key=p.house_key;
 ELSE
 -- The bank check is the final collection attempt. The property is locked.
 -- The disposition worker and the move-out producer can acquire the
 -- ownership row before the property. Avoid waiting in reverse lock order.
 PERFORM 1 FROM game_house_ownership o
  WHERE (o.world_id,o.house_key,o.owner_character_id,o.ownership_revision)=
   (w,p.house_key,p.owner_character_id,p.ownership_generation)
  FOR UPDATE NOWAIT;
 IF NOT FOUND THEN RAISE EXCEPTION 'house rent lost its ownership anchor' USING ERRCODE='23514'; END IF;
 SELECT * INTO competing FROM game_house_dispositions d WHERE d.world_id=w
  AND d.house_key=p.house_key AND d.state<>4 AND d.released_at IS NULL FOR UPDATE NOWAIT;
 UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()+interval '24 hours'
  WHERE world_id=w AND house_key=p.house_key;
 now_ms:=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
 IF competing.operation_id IS NOT NULL THEN
  -- An accepted sale uses a MOVE_OUT disposition but has its own escrow owner.
  IF competing.state<>1 OR competing.cause<>'MOVE_OUT'
   OR (competing.owner_character_id,competing.ownership_revision) IS DISTINCT FROM
      (p.owner_character_id,p.ownership_generation)
   OR grace_deadline>=to_timestamp(competing.due_at::numeric/1000)
   OR EXISTS(SELECT 1 FROM game_house_sale_offers o WHERE o.disposition=competing.operation_id AND o.state=2)
  THEN changed:=TRUE; RETURN; END IF;
  UPDATE game_house_dispositions SET state=4,cancelled_at=now_ms
   WHERE operation_id=competing.operation_id RETURNING operation_id::text INTO cancelled_operation;
 END IF;
 INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at,cause)
  SELECT w,p.house_key,o.owner_character_id,o.ownership_revision,1,now_ms,now_ms,'EVICTION'
  FROM game_house_ownership o WHERE (o.world_id,o.house_key,o.owner_character_id,o.ownership_revision)=
   (w,p.house_key,p.owner_character_id,p.ownership_generation)
  RETURNING operation_id::text INTO STRICT operation;
 UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE world_id=w AND runtime_scope_kind=2
  AND runtime_scope_house_key=p.house_key AND session_state IN(1,2);
 END IF;
 changed:=TRUE; RETURN;
END $$;

CREATE FUNCTION game_house_rent_tick(w UUID,n UUID,nr NUMERIC,secret BYTEA,OUT changed BOOLEAN,OUT operation TEXT,OUT cancelled_operation TEXT) RETURNS RECORD
LANGUAGE sql SECURITY DEFINER AS $$
 SELECT * FROM game_house_rent_tick_for_disposition(w,n,nr,secret,NULL::uuid)
$$;

DO $migration$
DECLARE
 body TEXT:=pg_get_functiondef('game_house_move_out_port(text,jsonb,uuid,numeric,bytea)'::regprocedure);
 anchor TEXT:='  PERFORM game_house_sale_prelock(o.operation_id);';
 arbitration TEXT:=$port$
  IF o.state=1 AND o.cause='MOVE_OUT' THEN
   SELECT to_jsonb(r) INTO result
    FROM game_house_rent_tick_for_disposition(w,n,nr,secret,o.operation_id) r;
   IF (result->>'changed')::boolean THEN
    -- A successful late collection also completes this worker pass. The next
    -- pass may advance the still-voluntary departure.
    IF result->>'operation' IS NULL THEN RETURN 'false'::jsonb; END IF;
    RETURN result;
   END IF;
  END IF;
$port$;
BEGIN
 IF strpos(body,anchor)=0 THEN
  RAISE EXCEPTION 'rent arbitration requires the disposition advancement owner';
 END IF;
 EXECUTE replace(body,anchor,anchor||arbitration);
 EXECUTE format('ALTER FUNCTION game_house_rent_tick_for_disposition(UUID,UUID,NUMERIC,BYTEA,UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END;
$migration$;
REVOKE ALL ON FUNCTION game_house_rent_tick_for_disposition(UUID,UUID,NUMERIC,BYTEA,UUID) FROM PUBLIC,oteryn_game_runtime,oteryn_game_control;
REVOKE ALL ON FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) TO oteryn_game_runtime;
