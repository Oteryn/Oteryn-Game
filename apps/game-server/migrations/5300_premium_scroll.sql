-- Premium scroll (Item 14758; docs/contracts/OTERYN_GAME_PREMIUM_SCROLL_GRANT_V1.md).
-- Premium time belongs to Platform. The burn (ItemUseCause 5300) and one request row for
-- 30 days commit together; a publisher sends the row until Platform stored its answer, and
-- only a stored REFUSED gives the scroll back, once, to the Character's Inbox.
--
-- Rollback: applied migrations are immutable. A successor turns the publisher switch off and
-- keeps every row as evidence of a burn, an answer or a return.

-- 1. ItemUseCause 5300 PremiumScroll: a burn only, of this one definition.
DO $$
DECLARE
 constraint_name TEXT;
 previous_rule TEXT;
BEGIN
 FOREACH constraint_name IN ARRAY ARRAY[
   'game_item_use_records_cause_kind_check','game_item_use_cause_shape'
 ] LOOP
   SELECT pg_get_expr(c.conbin,c.conrelid) INTO STRICT previous_rule
     FROM pg_constraint c
    WHERE c.conrelid='game_item_use_records'::regclass
      AND c.conname=constraint_name AND c.contype='c';
   EXECUTE format(
     'ALTER TABLE game_item_use_records DROP CONSTRAINT %I, ADD CONSTRAINT %I CHECK ((%s) OR (cause_kind=5300 AND shape=1))',
     constraint_name,constraint_name,previous_rule);
 END LOOP;
END $$;
ALTER TABLE game_item_use_records ADD CONSTRAINT game_premium_scroll_source CHECK (
 cause_kind<>5300 OR (
   shape=1 AND activity_instance_id IS NULL AND source_house_key IS NULL
   AND source_definition_family='Item'
   AND source_definition_production_key='oteryn:item.tibia.i14758'));

-- 2. One request per burn. state: 1 PENDING, 2 GRANTED, 3 REFUSED.
CREATE TABLE game_premium_scroll_grants (
 receipt_id UUID PRIMARY KEY CHECK(game_character_is_uuid_v7(receipt_id))
   REFERENCES game_item_use_records(transaction_id) DEFERRABLE INITIALLY DEFERRED,
 account_id UUID NOT NULL,
 character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
 world_id UUID NOT NULL,
 -- The used stack; several scrolls of one stack are several rows.
 item_instance_id UUID NOT NULL REFERENCES game_item_instances(item_instance_id),
 days SMALLINT NOT NULL CHECK(days=30),
 state SMALLINT NOT NULL DEFAULT 1 CHECK(state BETWEEN 1 AND 3),
 answer BYTEA CHECK(octet_length(answer) BETWEEN 1 AND 512),
 created_at_ms BIGINT NOT NULL
   DEFAULT floor(extract(epoch FROM statement_timestamp())*1000)::bigint,
 answered_at_ms BIGINT,
 attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts>=0),
 next_attempt_at_ms BIGINT NOT NULL DEFAULT 0,
 returned_item_instance_id UUID UNIQUE REFERENCES game_item_instances(item_instance_id)
   DEFERRABLE INITIALLY DEFERRED,
 return_transaction_id UUID UNIQUE CHECK(game_character_is_uuid_v7(return_transaction_id)),
 returned_xact_id XID8,
 created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
 CONSTRAINT game_premium_scroll_grant_answer CHECK(
   (state=1)=(answer IS NULL) AND (state=1)=(answered_at_ms IS NULL)),
 CONSTRAINT game_premium_scroll_grant_return CHECK(
   num_nonnulls(returned_item_instance_id,return_transaction_id,returned_xact_id) IN (0,3)
   AND (returned_item_instance_id IS NULL OR state=3))
);
CREATE INDEX game_premium_scroll_grants_account ON game_premium_scroll_grants(account_id);
CREATE INDEX game_premium_scroll_grants_character ON game_premium_scroll_grants(character_id);
CREATE INDEX game_premium_scroll_grants_item ON game_premium_scroll_grants(item_instance_id);
CREATE INDEX game_premium_scroll_grants_due
 ON game_premium_scroll_grants(next_attempt_at_ms,receipt_id) WHERE state=1;
CREATE INDEX game_premium_scroll_grants_unreturned
 ON game_premium_scroll_grants(receipt_id) WHERE state=3 AND returned_item_instance_id IS NULL;

-- An answer is final and never changes; an item is returned once.
CREATE FUNCTION game_premium_scroll_grant_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='INSERT' THEN
  IF NEW.state<>1 OR NEW.attempts<>0 OR NEW.returned_item_instance_id IS NOT NULL
   OR NEW.created_xact_id<>pg_current_xact_id() THEN
   RAISE EXCEPTION 'a premium scroll request starts pending' USING ERRCODE='23514';
  END IF;
  RETURN NEW;
 END IF;
 IF (NEW.receipt_id,NEW.account_id,NEW.character_id,NEW.world_id,NEW.item_instance_id,NEW.days,
     NEW.created_at_ms,NEW.created_xact_id)
   IS DISTINCT FROM (OLD.receipt_id,OLD.account_id,OLD.character_id,OLD.world_id,
     OLD.item_instance_id,OLD.days,OLD.created_at_ms,OLD.created_xact_id)
  OR (OLD.state<>1 AND (NEW.state,NEW.answer,NEW.answered_at_ms,NEW.attempts,NEW.next_attempt_at_ms)
   IS DISTINCT FROM (OLD.state,OLD.answer,OLD.answered_at_ms,OLD.attempts,OLD.next_attempt_at_ms))
  OR (OLD.returned_item_instance_id IS NOT NULL
   AND (NEW.returned_item_instance_id,NEW.return_transaction_id,NEW.returned_xact_id)
    IS DISTINCT FROM (OLD.returned_item_instance_id,OLD.return_transaction_id,OLD.returned_xact_id))
  OR (OLD.returned_item_instance_id IS NULL AND NEW.returned_item_instance_id IS NOT NULL
   AND (OLD.state<>3 OR NEW.returned_xact_id<>pg_current_xact_id())) THEN
  RAISE EXCEPTION 'a premium scroll answer and its return are final' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER game_premium_scroll_grants_guard BEFORE INSERT OR UPDATE ON game_premium_scroll_grants
 FOR EACH ROW EXECUTE FUNCTION game_premium_scroll_grant_guard();
CREATE TRIGGER game_premium_scroll_grants_no_delete BEFORE DELETE ON game_premium_scroll_grants
 FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_premium_scroll_grants_no_truncate BEFORE TRUNCATE ON game_premium_scroll_grants
 EXECUTE FUNCTION game_item_immutable();

-- 3. The burn and its request commit together: the same transaction, Character and scroll.
CREATE FUNCTION game_premium_scroll_grant_consistent() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE g game_premium_scroll_grants%ROWTYPE;
BEGIN
 IF TG_TABLE_NAME='game_premium_scroll_grants' THEN g:=NEW;
 ELSE
  SELECT * INTO g FROM game_premium_scroll_grants WHERE receipt_id=NEW.transaction_id;
  IF g.receipt_id IS NULL THEN
   RAISE EXCEPTION 'premium scroll burn lacks its request' USING ERRCODE='23514';
  END IF;
 END IF;
 IF NOT EXISTS (
  SELECT 1 FROM game_item_use_records u JOIN game_character_roots r USING(character_id)
   WHERE u.transaction_id=g.receipt_id AND u.cause_kind=5300
    AND u.created_xact_id=g.created_xact_id AND u.character_id=g.character_id
    AND u.world_id=g.world_id AND u.source_item_instance_id=g.item_instance_id
    AND r.account_id=g.account_id
 ) THEN RAISE EXCEPTION 'premium scroll request differs from its burn' USING ERRCODE='23514'; END IF;
 RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_premium_scroll_grant_consistent AFTER INSERT ON game_premium_scroll_grants
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_premium_scroll_grant_consistent();
CREATE CONSTRAINT TRIGGER game_premium_scroll_burn_consistent AFTER INSERT ON game_item_use_records
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN(NEW.cause_kind=5300)
 EXECUTE FUNCTION game_premium_scroll_grant_consistent();

-- 4. The return of one refused scroll. The Character may be offline and may have moved to
-- another World since: the Inbox of its present World takes the Item. NULL: nothing to return.
INSERT INTO game_character_inbox_cause_kinds VALUES('PREMIUM_SCROLL_RETURN');
CREATE FUNCTION game_premium_scroll_return(p_receipt UUID) RETURNS UUID
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
 g game_premium_scroll_grants%ROWTYPE;
 used game_item_use_records%ROWTYPE;
 home UUID;
 item UUID;
 mint UUID;
BEGIN
 SELECT * INTO g FROM game_premium_scroll_grants WHERE receipt_id=p_receipt FOR UPDATE;
 IF NOT FOUND OR g.state<>3 OR g.returned_item_instance_id IS NOT NULL THEN RETURN NULL; END IF;
 SELECT * INTO STRICT used FROM game_item_use_records WHERE transaction_id=p_receipt;
 SELECT world_id INTO STRICT home FROM game_character_roots
  WHERE character_id=g.character_id FOR KEY SHARE;
 item:=game_character_uuid_v7();
 mint:=game_character_uuid_v7();
 UPDATE game_premium_scroll_grants SET returned_item_instance_id=item,return_transaction_id=mint,
  returned_xact_id=pg_current_xact_id() WHERE receipt_id=p_receipt;
 INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
  definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
 VALUES(item,home,used.source_definition_family,used.source_definition_production_key,
  used.source_definition_revision_ref,1,1,mint);
 -- A scroll that was bound comes back bound.
 INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause)
  SELECT item,home,b.character_id,b.cause FROM game_item_bindings b
   WHERE b.item_instance_id=g.item_instance_id AND b.character_id=g.character_id;
 PERFORM game_character_inbox_deliver(item,g.character_id,home,'PREMIUM_SCROLL_RETURN',p_receipt::text);
 RETURN item;
END $$;

DO $$
DECLARE body TEXT; begin_at INT; signature TEXT;
BEGIN
 body:=pg_get_functiondef('game_item_mint_consistency_guard()'::regprocedure);
 begin_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
 IF begin_at=0 THEN RAISE EXCEPTION 'missing Item mint proof'; END IF;
 EXECUTE overlay(body PLACING $arm$BEGIN
    IF EXISTS(SELECT 1 FROM game_premium_scroll_grants g
               WHERE g.returned_item_instance_id=NEW.item_instance_id
                 AND g.return_transaction_id=NEW.minted_transaction_id
                 AND g.returned_xact_id=pg_current_xact_id()) THEN
        RETURN NULL;
    END IF;$arm$ FROM begin_at FOR 5);
 FOREACH signature IN ARRAY ARRAY['game_premium_scroll_grant_guard()',
  'game_premium_scroll_grant_consistent()','game_premium_scroll_return(uuid)'] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
 END LOOP;
END $$;

REVOKE ALL ON game_premium_scroll_grants FROM PUBLIC;
-- The return columns are written only by game_premium_scroll_return.
GRANT SELECT,INSERT ON game_premium_scroll_grants TO oteryn_game_runtime;
GRANT UPDATE(state,answer,answered_at_ms,attempts,next_attempt_at_ms)
 ON game_premium_scroll_grants TO oteryn_game_runtime;
GRANT SELECT ON game_premium_scroll_grants TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_premium_scroll_return(UUID) TO oteryn_game_runtime;
