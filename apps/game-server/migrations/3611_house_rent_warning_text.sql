-- The checked World catalogue supplies house names even with public exports disabled.
ALTER TABLE game_house_properties ADD COLUMN display_name TEXT
 CHECK(octet_length(display_name) BETWEEN 1 AND 64);

-- Admit vacant personal properties from the active World's checked map catalogue.
-- Property admission only refreshes the name on established properties.
CREATE OR REPLACE FUNCTION game_world_house_properties_admit(w UUID,ch UUID,g NUMERIC,epoch NUMERIC,map TEXT,p JSONB,n UUID,nr NUMERIC,secret BYTEA)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE digest BYTEA; renamed RECORD;
BEGIN
 IF game_node_prove_current_incarnation(n,nr,secret) IS DISTINCT FROM TRUE
  OR NOT EXISTS(SELECT 1 FROM game_runtime_scope_assignments ra
   WHERE ra.scope_kind=1 AND ra.world_id=w AND ra.channel_id=ch AND ra.state=1
    AND ra.ownership_generation=g AND ra.holder_node_id=n AND ra.holder_registration_revision=nr FOR SHARE)
 THEN RETURN false; END IF;
 SELECT e.server_digest INTO digest FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)
 WHERE a.world_id=w AND a.reset_epoch=epoch AND e.map_revision=map FOR SHARE OF a,e;
 IF NOT FOUND OR p IS NULL OR jsonb_typeof(p)<>'array' OR jsonb_array_length(p)>1000
  OR octet_length(p::text)>1048576 THEN RETURN false; END IF;

 -- Keep an ownership freeze local to its property. The trigger still locks
 -- the owner and checks closure state at the write boundary.
 FOR renamed IN
  SELECT hp.house_key,x->>'name' AS display_name
  FROM game_house_properties hp JOIN jsonb_array_elements(p) x
   ON hp.house_key=x->>'house_key' AND hp.kind=x->>'kind'
  WHERE hp.world_id=w AND hp.kind IN('private_house','shop')
   AND nullif(x->>'name','') IS NOT NULL AND hp.display_name IS DISTINCT FROM x->>'name'
  ORDER BY hp.house_key FOR UPDATE OF hp
 LOOP
  BEGIN
   UPDATE game_house_properties hp SET display_name=renamed.display_name,revision=hp.revision+1
   WHERE hp.world_id=w AND hp.house_key=renamed.house_key;
  EXCEPTION WHEN SQLSTATE '55000' THEN
   IF SQLERRM NOT IN ('account domain participant quarantined','reversible account closure domain prepare pending') THEN
    RAISE;
   END IF;
  END;
 END LOOP;

 WITH admitted AS (
  INSERT INTO game_house_properties(world_id,house_key,kind,rent_gold,content_digest,display_name)
  SELECT w,x->>'house_key',x->>'kind',(x->>'rent_gold')::bigint,digest,nullif(x->>'name','')
  FROM jsonb_array_elements(p) x WHERE x->>'kind' IN('private_house','shop')
  ORDER BY x->>'house_key'
  ON CONFLICT(world_id,house_key) DO NOTHING
  RETURNING world_id,house_key
 )
 INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref)
 SELECT world_id,house_key,1,game_character_uuid_v7() FROM admitted;
 RETURN true;
END $$;

DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_world_house_properties_admit(UUID,UUID,NUMERIC,NUMERIC,TEXT,JSONB,UUID,NUMERIC,BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_world_house_properties_admit(UUID,UUID,NUMERIC,NUMERIC,TEXT,JSONB,UUID,NUMERIC,BYTEA) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_world_house_properties_admit(UUID,UUID,NUMERIC,NUMERIC,TEXT,JSONB,UUID,NUMERIC,BYTEA) TO oteryn_game_runtime;

-- Crystal 201189f8, src/map/house/house.cpp:1000-1032.
-- The warning points at the eighth unpaid cycle on the configured schedule.
CREATE OR REPLACE FUNCTION game_house_rent_warning_copy(
 period_label TEXT, period INTERVAL, rent BIGINT, house_name TEXT,
 due_at TIMESTAMPTZ, warning SMALLINT, as_of TIMESTAMPTZ
) RETURNS TEXT LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
 SELECT format(E'Warning! \nThe %srent of %s gold for your house%s is payable.%s',
  coalesce(period_label || ' ',''),
  rent,
  CASE WHEN house_name IS NULL THEN '' ELSE format(' "%s"',house_name) END,
  CASE WHEN period IS NULL THEN '' ELSE format(' Have it within %s days or you will lose this house.',
   greatest(0,ceil(extract(epoch FROM (due_at+period*(8-warning)-as_of))/86400))) END)
$$;
REVOKE ALL ON FUNCTION game_house_rent_warning_copy(TEXT,INTERVAL,BIGINT,TEXT,TIMESTAMPTZ,SMALLINT,TIMESTAMPTZ) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_house_rent_warning_copy(TEXT,INTERVAL,BIGINT,TEXT,TIMESTAMPTZ,SMALLINT,TIMESTAMPTZ) TO oteryn_game_runtime;

-- A cancelled closure can restore a letter the eager backfill had to skip.
-- Inbox reads can format that historical mint without changing its custody.
CREATE OR REPLACE FUNCTION game_house_rent_legacy_warning_text(
 world UUID, letter UUID, mint_transaction UUID, inbox_owner UUID
) RETURNS TEXT LANGUAGE sql STABLE SET search_path=pg_catalog,public,pg_temp AS $$
 SELECT game_house_rent_warning_copy(
  CASE cfg.rent_period WHEN 'yearly' THEN 'annual' WHEN 'never' THEN NULL ELSE cfg.rent_period END,
  CASE cfg.rent_period WHEN 'daily' THEN interval '1 day' WHEN 'weekly' THEN interval '7 days'
   WHEN 'monthly' THEN interval '30 days' WHEN 'yearly' THEN interval '365 days' END,
  r.rent_gold,coalesce(p.display_name,c.name),r.rent_due_at,r.warning,statement_timestamp())
 FROM game_house_rent_letter_mints m
 JOIN game_house_rent_inbox_letters r
  ON r.letter_id=m.letter_id AND r.world_id=m.world_id AND r.owner_character_id=m.owner_character_id
 JOIN game_house_rent_config cfg ON cfg.singleton
 JOIN game_house_properties p ON p.world_id=r.world_id AND p.house_key=r.house_key
 LEFT JOIN game_public_house_catalogue c ON c.world_id=p.world_id AND c.house_key=p.house_key AND c.kind=p.kind
 WHERE m.world_id=world AND m.letter_id=letter AND m.transaction_id=mint_transaction AND m.owner_character_id=inbox_owner
$$;
REVOKE ALL ON FUNCTION game_house_rent_legacy_warning_text(UUID,UUID,UUID,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_house_rent_legacy_warning_text(UUID,UUID,UUID,UUID) TO oteryn_game_runtime;

CREATE OR REPLACE FUNCTION game_house_rent_tick(w UUID,n UUID,nr NUMERIC,secret BYTEA,OUT changed BOOLEAN,OUT operation TEXT) RETURNS RECORD
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE p game_house_properties; s game_house_rent_state; b game_account_bank_balances; entry UUID; payment UUID; letter UUID; letter_tx UUID; due_cycle TIMESTAMPTZ; now_ms BIGINT; period INTERVAL; period_label TEXT;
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
        AND d.house_key=hp.house_key AND d.state<>4)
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
  WHERE hp.world_id=w AND hp.owner_character_id IS NOT NULL AND hp.paid_until<=statement_timestamp() AND rs.next_rent_at<=statement_timestamp()
  ORDER BY rs.next_rent_at,hp.house_key LIMIT 1 FOR UPDATE OF hp,rs SKIP LOCKED;
 IF NOT FOUND THEN changed:=FALSE; RETURN; END IF;
 SELECT * INTO s FROM game_house_rent_state WHERE world_id=w AND house_key=p.house_key FOR UPDATE;
 due_cycle:=s.next_rent_at;
 SELECT * INTO b FROM game_account_bank_balances WHERE account_id=p.owner_account_id AND world_id=w FOR UPDATE;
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
  UPDATE game_house_rent_state SET warnings=0,next_rent_at=(SELECT paid_until FROM game_house_properties WHERE world_id=w AND house_key=p.house_key) WHERE world_id=w AND house_key=p.house_key;
  changed:=TRUE; RETURN;
 END IF;
 IF s.warnings<7 THEN
  UPDATE game_house_rent_state SET warnings=warnings+1,next_rent_at=next_rent_at+period WHERE world_id=w AND house_key=p.house_key RETURNING * INTO s;
  letter:=game_character_uuid_v7();letter_tx:=game_character_uuid_v7();
  INSERT INTO game_house_rent_inbox_letters(letter_id,world_id,house_key,owner_character_id,warning,rent_gold,rent_due_at)
   VALUES(letter,w,p.house_key,p.owner_character_id,s.warnings,p.rent_gold,due_cycle);
  INSERT INTO game_house_rent_letter_mints VALUES(letter,letter_tx,w,p.owner_character_id);
  INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
   VALUES(letter,w,'Item','oteryn:item.tibia.i3506','definition-r1',1,1,letter_tx);
  INSERT INTO game_item_text_revisions(item_instance_id,last_revision) VALUES(letter,1);
  INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision)
   VALUES(letter,game_house_rent_warning_copy(period_label,period,p.rent_gold,
    coalesce(p.display_name,(SELECT c.name FROM game_public_house_catalogue c
     WHERE c.world_id=w AND c.house_key=p.house_key AND c.kind=p.kind)),
    due_cycle,s.warnings,statement_timestamp()),statement_timestamp(),1);
  PERFORM game_character_inbox_deliver(letter,p.owner_character_id,w,'HOUSE_RENT_WARNING',letter::text);
 ELSE
  UPDATE game_house_rent_state SET next_rent_at=next_rent_at+period WHERE world_id=w AND house_key=p.house_key;
  IF NOT EXISTS(
   SELECT 1 FROM game_house_dispositions d WHERE d.world_id=w AND d.house_key=p.house_key
    AND d.cause='EVICTION' AND d.state<>4) THEN
   now_ms:=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
   BEGIN
    INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at,cause)
     SELECT w,p.house_key,o.owner_character_id,o.ownership_revision,1,now_ms,now_ms,'EVICTION' FROM game_house_ownership o
      WHERE o.world_id=w AND o.house_key=p.house_key RETURNING operation_id::text INTO operation;
    UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE world_id=w AND runtime_scope_kind=2
     AND runtime_scope_house_key=p.house_key AND session_state IN(1,2);
   EXCEPTION WHEN unique_violation THEN
    -- A competing disposition belongs to this house only. Keep its warning
    -- transition committed so the world worker can advance the next house.
    operation:=NULL;
   END;
  END IF;
 END IF;
 changed:=TRUE; RETURN;
END $$;
DO $$ BEGIN EXECUTE format('ALTER FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema()); END $$;
REVOKE ALL ON FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_house_rent_tick(UUID,UUID,NUMERIC,BYTEA) TO oteryn_game_runtime;

-- A legacy warning can block projection of its Inbox siblings. Repair only
-- proven live rent mints and restore the two transition guards before commit.
-- The custody guard stays enabled for both the item and its inscription.
DO $$
DECLARE legacy RECORD; period INTERVAL; period_label TEXT; text_rev NUMERIC;
BEGIN
 IF NOT EXISTS (
  SELECT 1 FROM game_house_rent_letter_mints m JOIN game_item_instances i
   ON i.item_instance_id=m.letter_id AND i.world_id=m.world_id
    AND i.minted_transaction_id=m.transaction_id
  WHERE i.lifecycle=1 AND i.definition_family='Item'
   AND i.definition_production_key='oteryn:item.tibia.i3506' AND i.definition_revision_ref='house-rent-warning'
 ) THEN RETURN; END IF;

 -- The old warning record has no schedule snapshot. Use the installed
 -- schedule and omit the deadline if collection is currently disabled.
 SELECT CASE rent_period WHEN 'daily' THEN interval '1 day' WHEN 'weekly' THEN interval '7 days'
  WHEN 'monthly' THEN interval '30 days' WHEN 'yearly' THEN interval '365 days' END,
  CASE rent_period WHEN 'yearly' THEN 'annual' WHEN 'never' THEN NULL ELSE rent_period END
  INTO period,period_label FROM game_house_rent_config;

 ALTER TABLE game_item_instances DISABLE TRIGGER game_item_instance_guard,
  DISABLE TRIGGER game_item_instance_change_proven;
 FOR legacy IN
  SELECT r.letter_id,r.rent_gold,r.rent_due_at,r.warning,coalesce(p.display_name,c.name) AS house_name
  FROM game_house_rent_letter_mints m
  JOIN game_item_instances i ON i.item_instance_id=m.letter_id AND i.world_id=m.world_id
   AND i.minted_transaction_id=m.transaction_id
  JOIN game_house_rent_inbox_letters r
   ON r.letter_id=m.letter_id AND r.world_id=m.world_id AND r.owner_character_id=m.owner_character_id
  JOIN game_house_properties p ON p.world_id=r.world_id AND p.house_key=r.house_key
  LEFT JOIN game_public_house_catalogue c ON c.world_id=p.world_id AND c.house_key=p.house_key AND c.kind=p.kind
  WHERE i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key='oteryn:item.tibia.i3506'
   AND i.definition_revision_ref='house-rent-warning'
  ORDER BY i.item_instance_id
 LOOP
  BEGIN
   UPDATE game_item_instances SET definition_revision_ref='definition-r1'
   WHERE item_instance_id=legacy.letter_id;
   IF NOT EXISTS (SELECT 1 FROM game_item_texts WHERE item_instance_id=legacy.letter_id) THEN
    INSERT INTO game_item_text_revisions(item_instance_id,last_revision) VALUES(legacy.letter_id,1)
     ON CONFLICT (item_instance_id) DO UPDATE SET last_revision=game_item_text_revisions.last_revision+1
     RETURNING last_revision INTO text_rev;
    INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision)
     VALUES(legacy.letter_id,game_house_rent_warning_copy(period_label,period,legacy.rent_gold,legacy.house_name,
      legacy.rent_due_at,legacy.warning,statement_timestamp()),statement_timestamp(),text_rev);
   END IF;
  EXCEPTION WHEN SQLSTATE '55000' THEN
   IF SQLERRM NOT IN ('quarantined item custody','quarantined character custody') THEN
    RAISE;
   END IF;
  END;
 END LOOP;
 SET CONSTRAINTS ALL IMMEDIATE;
 ALTER TABLE game_item_instances ENABLE TRIGGER game_item_instance_guard,
  ENABLE TRIGGER game_item_instance_change_proven;
END $$;
