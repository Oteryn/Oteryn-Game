-- A World item contribution reuses the existing counted carried-source audit.
DO $migration$
DECLARE name text; prior text; body text; start_at integer; old text;
BEGIN
 FOREACH name IN ARRAY ARRAY['game_item_action_count_shape','game_item_consume_transform_parent_capacity_check'] LOOP
  SELECT pg_get_expr(conbin,conrelid) INTO STRICT prior FROM pg_constraint
   WHERE conrelid='game_item_consume_transform_records'::regclass AND conname=name;
  EXECUTE format('ALTER TABLE game_item_consume_transform_records DROP CONSTRAINT %I',name);
  EXECUTE format(
   'ALTER TABLE game_item_consume_transform_records ADD CONSTRAINT %I CHECK ((%s) OR recipe=''oteryn:world-change.contribution'')',
   name,prior);
 END LOOP;

 body:=pg_get_functiondef('game_item_consume_transform_complete(uuid)'::regprocedure);
 old:='r.recipe IN(''oteryn:dispenser.fill'',''oteryn:cake.baker-substances'')';
 IF strpos(body,old)=0 THEN RAISE EXCEPTION 'missing counted action completion boundary'; END IF;
 EXECUTE replace(body,old,'r.recipe IN(''oteryn:dispenser.fill'',''oteryn:cake.baker-substances'',''oteryn:world-change.contribution'')');

 body:=pg_get_functiondef('game_item_instance_guard()'::regprocedure);
 start_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
 IF start_at=0 THEN RAISE EXCEPTION 'missing action instance guard boundary'; END IF;
 EXECUTE overlay(body placing E'BEGIN\n'||$arm$
 IF TG_OP='UPDATE' AND EXISTS(
   SELECT 1 FROM game_item_consume_transform_records r
   WHERE r.recipe='oteryn:world-change.contribution' AND r.created_xact_id=pg_current_xact_id()
    AND r.transaction_id=NEW.last_transaction_id AND r.source_item_instance_id=OLD.item_instance_id
    AND r.before_item=to_jsonb(OLD) AND NEW.quantity=OLD.quantity-r.source_count
 ) THEN
  IF NEW.lifecycle<>(CASE WHEN NEW.quantity=0 THEN 2 ELSE 1 END)
    OR (to_jsonb(NEW)-ARRAY['quantity','lifecycle','last_transaction_id']) IS DISTINCT FROM
       (to_jsonb(OLD)-ARRAY['quantity','lifecycle','last_transaction_id'])
  THEN RAISE EXCEPTION 'World contribution changes only its declared stack' USING ERRCODE='23514'; END IF;
  RETURN NEW;
 END IF;
$arm$ from start_at for 5);
END $migration$;

ALTER TABLE game_item_consume_transform_records ADD CONSTRAINT game_item_world_contribution_shape CHECK(
 recipe<>'oteryn:world-change.contribution' OR (
  consume_source AND source_kind IN (1,4) AND source_count BETWEEN 1 AND 100
  AND source_count<=(before_item->>'quantity')::bigint
  AND source_count=(effects->>'accepted')::bigint
  AND before_item->>'definition_production_key'=effects->>'item'
  AND secondary_item_instance_id=source_item_instance_id
  AND outputs='[]'::jsonb AND extra_inputs='[]'::jsonb
 ) IS TRUE
);

CREATE FUNCTION game_item_world_contribution_proven() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NOT EXISTS (
  SELECT 1 FROM game_world_change_contributions c
  WHERE c.world_id=NEW.world_id AND c.reset_epoch=(NEW.effects->>'reset_epoch')::numeric
   AND c.operation_id=uuid_send(NEW.transaction_id)
   AND c.resource=NEW.effects->>'resource' AND c.amount=NEW.source_count
   AND c.resulting_tally=(NEW.effects->>'after')::numeric
   AND c.xmin=pg_current_xact_id()::xid
 ) THEN
  RAISE EXCEPTION 'World contribution requires its atomic tally receipt' USING ERRCODE='23514';
 END IF;
 RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER game_item_world_contribution_proven
 AFTER INSERT ON game_item_consume_transform_records DEFERRABLE INITIALLY DEFERRED
 FOR EACH ROW WHEN (NEW.recipe='oteryn:world-change.contribution')
 EXECUTE FUNCTION game_item_world_contribution_proven();

DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_item_world_contribution_proven() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_item_world_contribution_proven() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_item_world_contribution_proven() TO oteryn_game_runtime;

-- A repeatable quest donation pays its carried take into the World tally
-- instead of a MINT or XP obligation. Prove that tally receipt was written in
-- this transaction for this exact command, callback, resource and amount.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_carried_repeatable_complete(game_quest_reward_sources)'::regprocedure);
    anchor TEXT := 'IF p.mint_transaction_id IS NOT NULL OR expected_xp_amount IS NULL THEN RETURN FALSE; END IF;';
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'Missing exact carried payment anchor for World contributions';
    END IF;
    body := replace(body,anchor,$payment$IF p.mint_transaction_id IS NOT NULL
            OR (expected_xp_amount IS NULL AND NOT p.plan ? 'world_contribution')
        THEN RETURN FALSE; END IF;$payment$);
    anchor := '    SELECT * INTO r FROM game_character_quest_receipts';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'Missing exact carried receipt anchor for World contributions';
    END IF;
    body := replace(body,anchor,$proof$    IF p.plan ? 'world_contribution' AND NOT coalesce(
        jsonb_typeof(p.plan->'world_contribution')='string'
        AND p.plan->'give'='null'::jsonb
        AND coalesce(p.plan->'experience','null'::jsonb)='null'::jsonb
        AND jsonb_array_length(p.plan->'take')=1
        AND p.plan#>>'{take,0,count}' ~ '^[1-9][0-9]{0,4}$'
        AND EXISTS(SELECT 1 FROM game_world_change_contributions c
            JOIN (VALUES('swamp_fever','oteryn:item.tibia.i12517','medicine'))
                AS rule(contribution,item,resource)
              ON rule.contribution=p.plan->>'world_contribution'
             AND rule.item=p.plan#>>'{take,0,item}' AND rule.resource=c.resource
            JOIN game_world_reset_active a
              ON a.world_id=c.world_id AND a.reset_epoch=c.reset_epoch
            WHERE c.xmin=pg_current_xact_id()::xid
              AND c.amount=(p.plan#>>'{take,0,count}')::bigint
              AND c.operation_id=substring(sha256(
                    uuid_send(p.character_id)||uuid_send(p.cause_id)
                    ||int8send((CASE WHEN p.cause_ordinal>=9223372036854775808
                        THEN p.cause_ordinal-18446744073709551616
                        ELSE p.cause_ordinal END)::bigint)
                    ||convert_to(p.plan->>'key','UTF8')) FROM 1 FOR 16)),
        false)
    THEN RETURN FALSE; END IF;
$proof$ || anchor);
    EXECUTE body;
    EXECUTE format('ALTER FUNCTION game_quest_carried_repeatable_complete(game_quest_reward_sources) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
