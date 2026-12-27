-- A quest script turns the item that a player wears into another one, for example an amulet that
-- is charged. The instance and its slot stay; only the definition changes. One command of one
-- session exchanges once, and its receipt answers every repeat.
CREATE TABLE game_worn_item_exchanges (
 transaction_id UUID PRIMARY KEY DEFAULT game_character_uuid_v7(),
 item_instance_id UUID NOT NULL REFERENCES game_item_instances,
 character_id UUID NOT NULL,
 game_session_id UUID NOT NULL,
 command_id NUMERIC(20,0) NOT NULL CHECK(command_id BETWEEN 1 AND 18446744073709551615),
 from_key TEXT NOT NULL CHECK(octet_length(from_key) BETWEEN 1 AND 512),
 to_key TEXT NOT NULL CHECK(octet_length(to_key) BETWEEN 1 AND 512),
 before_item JSONB NOT NULL,
 slot SMALLINT NOT NULL,
 equipment_before JSONB NOT NULL,
 occurred_at_ms BIGINT NOT NULL,
 created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
 UNIQUE(game_session_id,command_id),
 CHECK(from_key<>to_key)
);
CREATE INDEX game_worn_item_exchange_item ON game_worn_item_exchanges(item_instance_id);
CREATE TRIGGER game_worn_item_exchange_immutable BEFORE UPDATE OR DELETE ON game_worn_item_exchanges
 FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_worn_item_exchange_no_truncate BEFORE TRUNCATE ON game_worn_item_exchanges
 EXECUTE FUNCTION game_item_reject_truncate();

-- p_slots: the places on the body that both items may take.
-- outcome 1: exchanged now. 2: this command did it before. 3: the item is not worn there.
-- 4: the session is not the current one, or the command was another exchange.
CREATE FUNCTION game_worn_item_exchange(p_session UUID,p_command NUMERIC,p_generation NUMERIC,
 p_connection NUMERIC,p_from TEXT,p_to TEXT,p_slots SMALLINT[])
RETURNS TABLE(outcome SMALLINT,transaction_ref UUID,item UUID,occurred BIGINT)
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
 r game_worn_item_exchanges%ROWTYPE; i game_item_instances%ROWTYPE;
 s game_durability_reconnect_sessions%ROWTYPE; es game_character_equipment_state%ROWTYPE;
 worn RECORD;
BEGIN
 SELECT * INTO r FROM game_worn_item_exchanges h
  WHERE h.game_session_id=p_session AND h.command_id=p_command;
 IF FOUND THEN
  RETURN QUERY SELECT (CASE WHEN r.from_key=p_from AND r.to_key=p_to THEN 2 ELSE 4 END)::smallint,
   r.transaction_id,r.item_instance_id,r.occurred_at_ms;
  RETURN;
 END IF;
 SELECT * INTO s FROM game_durability_reconnect_sessions s0 WHERE s0.game_session_id=p_session;
 IF NOT FOUND
  OR s.current_transport_ref IS NULL
  OR s.session_state <> (CASE WHEN COALESCE(s.fresh_replay_key,s.initial_fresh_replay_key) IS NOT NULL
                             THEN 2 ELSE 1 END)
  OR s.runtime_scope_kind<>1
  OR s.scope_ownership_generation IS DISTINCT FROM p_generation
  OR s.current_generation IS DISTINCT FROM p_connection
  OR NOT EXISTS(SELECT 1 FROM game_durability_admission_character_guards g WHERE g.character_id=s.character_id
   AND g.eligible AND g.holder_game_session_id=p_session AND g.lease_generation=s.character_lease_generation)
  OR NOT EXISTS(SELECT 1 FROM game_runtime_scope_assignments a WHERE a.world_id=s.runtime_scope_world_id
   AND a.channel_id=s.runtime_scope_channel_id AND a.state=1 AND a.ownership_generation=p_generation)
 THEN
  RETURN QUERY SELECT 4::smallint,NULL::uuid,NULL::uuid,NULL::bigint;
  RETURN;
 END IF;
 SELECT * INTO es FROM game_character_equipment_state e WHERE e.character_id=s.character_id FOR UPDATE;
 SELECT q.item_instance_id,q.slot INTO worn
  FROM game_character_equipment_slots q JOIN game_item_instances n USING(item_instance_id)
  WHERE q.character_id=s.character_id AND n.definition_family='Item'
   AND n.definition_production_key=p_from AND q.slot=ANY(p_slots)
  ORDER BY q.slot LIMIT 1;
 IF worn.item_instance_id IS NULL OR es.character_id IS NULL THEN
  RETURN QUERY SELECT 3::smallint,NULL::uuid,NULL::uuid,NULL::bigint;
  RETURN;
 END IF;
 -- A single plain item: nothing that belongs to its old definition would be left behind.
 SELECT * INTO i FROM game_item_instances n WHERE n.item_instance_id=worn.item_instance_id
   AND n.world_id=s.runtime_scope_world_id AND n.lifecycle=1 AND n.quantity=1
   AND NOT EXISTS(SELECT 1 FROM game_item_keys k WHERE k.item_instance_id=n.item_instance_id)
   AND NOT EXISTS(SELECT 1 FROM game_item_timed_states t WHERE t.item_instance_id=n.item_instance_id)
   AND NOT EXISTS(SELECT 1 FROM game_item_texts t WHERE t.item_instance_id=n.item_instance_id)
   AND NOT EXISTS(SELECT 1 FROM game_item_imbuements b WHERE b.item_instance_id=n.item_instance_id)
   AND NOT EXISTS(SELECT 1 FROM game_item_container_entries c WHERE c.parent_item_instance_id=n.item_instance_id)
   AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries c WHERE c.parent_item_instance_id=n.item_instance_id)
  FOR UPDATE;
 IF NOT FOUND THEN
  RETURN QUERY SELECT 3::smallint,NULL::uuid,NULL::uuid,NULL::bigint;
  RETURN;
 END IF;
 r.transaction_id:=game_character_uuid_v7();
 r.item_instance_id:=i.item_instance_id;
 r.character_id:=s.character_id;
 r.game_session_id:=p_session;
 r.command_id:=p_command;
 r.from_key:=p_from;
 r.to_key:=p_to;
 r.before_item:=to_jsonb(i);
 r.slot:=worn.slot;
 r.equipment_before:=to_jsonb(es);
 r.occurred_at_ms:=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
 r.created_xact_id:=pg_current_xact_id();
 INSERT INTO game_worn_item_exchanges SELECT (r).*;
 UPDATE game_item_instances n SET definition_production_key=p_to,last_transaction_id=r.transaction_id
  WHERE n.item_instance_id=r.item_instance_id;
 UPDATE game_character_equipment_state e SET revision=e.revision+1,last_transaction_id=r.transaction_id
  WHERE e.character_id=r.character_id;
 RETURN QUERY SELECT 1::smallint,r.transaction_id,r.item_instance_id,r.occurred_at_ms;
END $$;

-- Only the function above inserts receipts. The change must be the exact one of a receipt of this
-- transaction, so no other writer of items can borrow it.
CREATE FUNCTION game_worn_item_exchange_change(p_old JSONB,p_new JSONB) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
 SELECT EXISTS(SELECT 1 FROM game_worn_item_exchanges r
  WHERE r.transaction_id=(p_new->>'last_transaction_id')::uuid
   AND r.created_xact_id=pg_current_xact_id() AND r.before_item=p_old
   AND p_new->>'definition_production_key'=r.to_key
   AND (p_new-ARRAY['definition_production_key','last_transaction_id','state_revision'])
     =(p_old-ARRAY['definition_production_key','last_transaction_id','state_revision']))
$$;

DO $migration$
DECLARE proc TEXT; body TEXT; arm TEXT; start_at INTEGER;
BEGIN
 FOREACH proc IN ARRAY ARRAY['game_item_instance_guard','game_item_instance_change_proven','game_equipment_state_proven'] LOOP
  body:=pg_get_functiondef((proc||'()')::regprocedure);
  start_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
  IF start_at=0 THEN RAISE EXCEPTION 'missing worn exchange guard predecessor %',proc; END IF;
  CASE proc
   WHEN 'game_item_instance_guard' THEN arm:=$arm$
    IF TG_OP='UPDATE' AND NEW.state_revision=OLD.state_revision
       AND game_worn_item_exchange_change(to_jsonb(OLD),to_jsonb(NEW)) THEN
      NEW.state_revision:=OLD.state_revision+1;
      RETURN NEW;
    END IF;
   $arm$;
   WHEN 'game_item_instance_change_proven' THEN arm:=$arm$
    IF TG_OP='UPDATE' AND NEW.state_revision=OLD.state_revision+1
       AND game_worn_item_exchange_change(to_jsonb(OLD),to_jsonb(NEW)) THEN RETURN NULL; END IF;
   $arm$;
   ELSE arm:=$arm$
    IF TG_OP='UPDATE' AND NEW.revision=OLD.revision+1
      AND (to_jsonb(NEW)-ARRAY['revision','last_transaction_id'])=(to_jsonb(OLD)-ARRAY['revision','last_transaction_id'])
      AND EXISTS(SELECT 1 FROM game_worn_item_exchanges r JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
        WHERE r.transaction_id=NEW.last_transaction_id AND r.created_xact_id=pg_current_xact_id()
          AND r.equipment_before=to_jsonb(OLD) AND i.last_transaction_id=r.transaction_id)
    THEN RETURN NULL; END IF;
   $arm$;
  END CASE;
  EXECUTE overlay(body placing E'BEGIN\n'||arm FROM start_at FOR 5);
 END LOOP;

 FOREACH proc IN ARRAY ARRAY['game_worn_item_exchange(uuid,numeric,numeric,numeric,text,text,smallint[])',
  'game_worn_item_exchange_change(jsonb,jsonb)'] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',proc,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',proc);
 END LOOP;
END $migration$;

REVOKE ALL ON game_worn_item_exchanges FROM PUBLIC;
GRANT SELECT ON game_worn_item_exchanges TO oteryn_game_runtime;
GRANT SELECT ON game_worn_item_exchanges TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_worn_item_exchange(uuid,numeric,numeric,numeric,text,text,smallint[]),
 game_worn_item_exchange_change(jsonb,jsonb) TO oteryn_game_runtime;
