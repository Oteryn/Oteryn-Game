-- Native kills extend the existing carried consumption and equipment guards.
ALTER TABLE game_quest_callback_consumptions
    DROP CONSTRAINT game_quest_callback_consumptions_cause_ordinal_check,
    ADD CONSTRAINT game_quest_callback_consumptions_cause_ordinal_check
        CHECK (cause_ordinal BETWEEN 0 AND 18446744073709551615
            AND (cause_ordinal<>0 OR location_kind='equipment'));

CREATE FUNCTION game_quest_callback_kill_outfit_matches(
    consumption game_quest_callback_consumptions,
    receipt game_character_quest_receipts
) RETURNS BOOLEAN LANGUAGE SQL STABLE AS $body$
    SELECT receipt.cause_kind='creature_death'
        AND consumption.cause_ordinal=0 AND consumption.location_kind='equipment'
        AND consumption.quantity=1 AND consumption.replacement IS NULL
        AND jsonb_typeof(plan#>'{kill_outfit,consume_equipped}')='array'
        AND plan->>'grant'=(plan#>>'{kill_outfit,outfit,outfit}') || '/quest-grant/'
            || (plan#>>'{kill_outfit,outfit,addons}')
        AND EXISTS(SELECT 1 FROM jsonb_array_elements(plan#>'{kill_outfit,consume_equipped}') req
            WHERE req->>'slot'=consumption.before_location->>'slot'
                AND req->>'item'=consumption.before_item->>'definition_production_key')
        AND EXISTS(SELECT 1 FROM game_character_equipment_state s
            WHERE s.character_id=consumption.character_id
                AND s.last_transaction_id=consumption.transaction_id
                AND s.revision=(plan->>'equipment_revision')::numeric+1)
        AND NOT EXISTS(SELECT 1 FROM jsonb_array_elements(plan#>'{kill_outfit,consume_equipped}') req
            WHERE NOT EXISTS(SELECT 1 FROM game_quest_callback_consumptions c
                WHERE c.transaction_id=consumption.transaction_id
                    AND c.character_id=consumption.character_id
                    AND c.cause_id=consumption.cause_id AND c.cause_ordinal=0
                    AND c.transition_key=consumption.transition_key AND c.proof=consumption.proof
                    AND c.location_kind='equipment' AND c.quantity=1 AND c.replacement IS NULL
                    AND c.before_location->>'slot'=req->>'slot'
                    AND c.before_item->>'definition_production_key'=req->>'item'
                    AND c.created_xact_id=pg_current_xact_id()))
        AND EXISTS(SELECT 1 FROM game_character_roots ch
            JOIN game_account_appearance_unlocks u USING(account_id)
            JOIN game_account_appearance_unlock_receipts g USING(grant_occurrence_id,account_id,unlock_key)
            WHERE ch.character_id=consumption.character_id AND g.granting_character_id=ch.character_id
                AND g.unlock_key=plan->>'grant' AND g.source_kind='quest'
                AND g.content_revision='crystal-9f5a72c-quest-rewards-v1'
                AND g.source_event_id=convert_to('oteryn:quest-callback-outfit:v1','UTF8') || decode('00','hex')
                    || uuid_send(ch.character_id) || uuid_send(receipt.cause_id) || convert_to(g.unlock_key,'UTF8')
                AND g.xmin=pg_current_xact_id()::text::xid)
    FROM (SELECT convert_from(consumption.proof,'UTF8')::jsonb AS plan) proof
$body$;

DO $migration$
DECLARE definition TEXT; anchor TEXT; begin_at INT;
BEGIN
    definition:=pg_get_functiondef('game_quest_callback_complete()'::regprocedure);
    anchor:='r.cause_kind=''use''';
    IF (length(definition)-length(replace(definition,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'unexpected native kill carried completion guard';
    END IF;
    EXECUTE replace(definition,anchor,
        '(CASE WHEN NEW.cause_ordinal=0 THEN coalesce(game_quest_callback_kill_outfit_matches(NEW,r),false) ELSE r.cause_kind=''use'' END)');

    definition:=pg_get_functiondef('game_equipment_state_proven()'::regprocedure);
    begin_at:=regexp_instr(definition,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN
        RAISE EXCEPTION 'unexpected native kill equipment state guard';
    END IF;
    EXECUTE overlay(definition placing $arm$BEGIN
        IF NEW.combat_mode IS NOT DISTINCT FROM OLD.combat_mode
            AND EXISTS(SELECT 1 FROM game_quest_callback_consumptions c
                WHERE c.transaction_id=NEW.last_transaction_id
                    AND c.character_id=NEW.character_id AND c.cause_ordinal=0
                    AND c.location_kind='equipment' AND c.created_xact_id=pg_current_xact_id()
                    AND convert_from(c.proof,'UTF8')::jsonb->>'equipment_revision'=OLD.revision::text)
        THEN RETURN NULL; END IF;
    $arm$ from begin_at for 5);
    EXECUTE format('ALTER FUNCTION game_quest_callback_kill_outfit_matches(game_quest_callback_consumptions,game_character_quest_receipts) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

REVOKE ALL ON FUNCTION game_quest_callback_kill_outfit_matches(
    game_quest_callback_consumptions,game_character_quest_receipts) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_callback_kill_outfit_matches(
    game_quest_callback_consumptions,game_character_quest_receipts) TO oteryn_game_runtime;
-- QuestState owns the revision; the NPC receipt still proves the fee and blessing.
ALTER TABLE game_character_npc_purchase_receipts
 ADD COLUMN quest_transition_key TEXT,
 ADD COLUMN quest_discount_gold BIGINT,
 ADD CONSTRAINT game_npc_purchase_quest_shape CHECK (
   (quest_transition_key IS NULL AND quest_discount_gold IS NULL) OR
   (quest_transition_key IS NOT NULL AND quest_discount_gold IS NOT NULL
    AND quest_discount_gold >= 0 AND cause_kind=3 AND blessing_key IS NOT NULL));

ALTER TABLE game_character_npc_stage_receipts
 ADD COLUMN quest_transition_key TEXT,
 ADD COLUMN service_key TEXT,
 DROP CONSTRAINT game_character_npc_stage_receipts_npc_key_check,
 ADD CONSTRAINT game_npc_stage_service_shape CHECK (
   (quest_transition_key IS NULL AND service_key IS NULL AND npc_key='oteryn:npc.kawill') OR
   (quest_transition_key IS NOT NULL AND service_key IS NOT NULL
    AND service_key ~ '^oteryn:service\.blessing\.[a-z_]+$'
    AND (service_key <> 'oteryn:service.blessing.phoenix_prerequisite' OR npc_key='oteryn:npc.kawill')));

DO $$ DECLARE body TEXT; patched TEXT; BEGIN
 body:=regexp_replace(pg_get_viewdef('game_character_premium_revision_chain'::regclass,true),';[[:space:]]*$','');
 patched:=regexp_replace(body,
   'FROM (game_character_npc_(purchase|stage)_receipts)([[:space:]]+UNION ALL|$)',
   'FROM \1 WHERE quest_transition_key IS NULL\3', 'g');
 IF patched=body OR (length(patched)-length(body))<>2*length(' WHERE quest_transition_key IS NULL')
 THEN RAISE EXCEPTION 'missing NPC receipt chain arms'; END IF;
 EXECUTE 'CREATE OR REPLACE VIEW game_character_premium_revision_chain WITH(security_invoker=true) AS '||patched;
END $$;

CREATE FUNCTION game_npc_quest_blessing_guard() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE regular_price BIGINT;
BEGIN
 IF NEW.quest_transition_key IS NULL THEN RETURN NULL; END IF;
 IF NOT EXISTS (
   SELECT 1 FROM game_character_quest_receipts q WHERE q.character_id=NEW.character_id
      AND q.cause_kind='command' AND q.cause_id=NEW.command_session_id AND q.cause_ordinal=NEW.command_id
      AND q.transition_key=NEW.quest_transition_key
      AND q.original_character_revision=NEW.original_character_revision
      AND q.committed_character_revision=NEW.committed_character_revision
      AND q.created_xact_id=pg_current_xact_id() AND NOT q.completes
      AND cardinality(q.track_keys)=1 AND q.values_after[1]-q.values_before[1]=1
 ) OR NEW.created_xact_id<>pg_current_xact_id() THEN
   RAISE EXCEPTION 'NPC quest blessing requires the same transaction stage receipt' USING ERRCODE='23514';
 END IF;
 IF TG_TABLE_NAME='game_character_npc_purchase_receipts' THEN
   regular_price:=CASE
     WHEN NEW.service_key='oteryn:service.blessing.twist_of_fate' THEN
       CASE WHEN NEW.level_before<=30 THEN 2000 WHEN NEW.level_before<270 THEN 2000+200*(NEW.level_before-30) ELSE 50000 END
     WHEN NEW.service_key IN ('oteryn:service.blessing.blood_of_the_mountain','oteryn:service.blessing.heart_of_the_mountain') THEN
       CASE WHEN NEW.level_before<=30 THEN 2600 WHEN NEW.level_before<120 THEN 2600+260*(NEW.level_before-30) ELSE 26000+100*(NEW.level_before-120) END
     ELSE CASE WHEN NEW.level_before<=30 THEN 2000 WHEN NEW.level_before<120 THEN 2000+200*(NEW.level_before-30) ELSE 20000+75*(NEW.level_before-120) END END;
   IF NEW.fee_gold_units<>regular_price-NEW.quest_discount_gold THEN
     RAISE EXCEPTION 'NPC quest blessing requires exact locked-level discount' USING ERRCODE='23514';
   END IF;
 ELSIF NEW.service_key<>'oteryn:service.blessing.phoenix_prerequisite' AND NOT EXISTS (
   SELECT 1 FROM game_character_blessings b WHERE b.character_id=NEW.character_id
     AND b.blessing_key='oteryn:blessing.'||substr(NEW.service_key,25)
 ) THEN
   RAISE EXCEPTION 'NPC quest stage without a fee requires an owned blessing' USING ERRCODE='23514';
 END IF;
 RETURN NULL;
END $$;

-- Keep ordinary quote, Twist eligibility, Phoenix provenance and command exclusivity checks.
DO $$ DECLARE body TEXT; patched TEXT; BEGIN
 body:=pg_get_functiondef('game_s10_blessing_quote_guard()'::regprocedure);
 patched:=replace(body, 'IF NEW.service_key IN', 'IF NEW.quest_transition_key IS NULL AND NEW.service_key IN');
 IF patched=body THEN RAISE EXCEPTION 'missing ordinary blessing quote guard'; END IF;
 EXECUTE patched;

 body:=pg_get_functiondef('game_s10_phoenix_guard()'::regprocedure);
 patched:=replace(body,
   $old$IF NOT EXISTS(SELECT 1 FROM game_character_roots c JOIN game_character_phoenix_prerequisites p USING(character_id)$old$,
   $new$IF ((NEW.service_key IS NULL OR NEW.service_key='oteryn:service.blessing.phoenix_prerequisite')
     AND NOT EXISTS(SELECT 1 FROM game_character_roots c JOIN game_character_phoenix_prerequisites p USING(character_id)$new$);
 IF patched=body THEN RAISE EXCEPTION 'missing Phoenix stage guard'; END IF;
 body:=replace(patched,
   'AND p.grant_occurrence_id=NEW.purchase_occurrence_id AND p.active',
   'AND (p.grant_occurrence_id=NEW.purchase_occurrence_id OR NEW.quest_transition_key IS NOT NULL) AND p.active');
 IF body=patched THEN RAISE EXCEPTION 'missing Phoenix provenance guard'; END IF;
 patched:=replace(body,
   'AND NEW.created_xact_id=pg_current_xact_id())',
   'AND NEW.created_xact_id=pg_current_xact_id()))');
 IF patched=body THEN RAISE EXCEPTION 'missing Phoenix transaction guard'; END IF;
 EXECUTE patched;

 EXECUTE format('ALTER FUNCTION game_npc_quest_blessing_guard() SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $$;

CREATE CONSTRAINT TRIGGER game_npc_purchase_quest_blessing
 AFTER INSERT ON game_character_npc_purchase_receipts DEFERRABLE INITIALLY DEFERRED
 FOR EACH ROW EXECUTE FUNCTION game_npc_quest_blessing_guard();
CREATE CONSTRAINT TRIGGER game_npc_stage_quest_blessing
 AFTER INSERT ON game_character_npc_stage_receipts DEFERRABLE INITIALLY DEFERRED
 FOR EACH ROW EXECUTE FUNCTION game_npc_quest_blessing_guard();
REVOKE ALL ON FUNCTION game_npc_quest_blessing_guard() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_npc_quest_blessing_guard() TO oteryn_game_runtime;
-- The pinned Item XML gives Heoni the same 500-second terminal Ground form as Glitterscale.
DO $heoni$
DECLARE
    body TEXT;
    anchor TEXT;
BEGIN
    body := pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
    anchor := 'WHEN ''oteryn:item.tibia.i11589'' THEN ARRAY[11589]';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Heoni corpse chain registry layout changed';
    END IF;
    EXECUTE replace(body, anchor, anchor ||
        ' WHEN ''oteryn:item.tibia.i11590'' THEN ARRAY[11590]');

    body := pg_get_functiondef('game_source_corpse_durations_v1(text)'::regprocedure);
    anchor := 'WHEN p_key=''oteryn:item.tibia.i11589'' THEN ARRAY[500000]::BIGINT[]';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Heoni corpse duration registry layout changed';
    END IF;
    EXECUTE replace(body, anchor, anchor ||
        ' WHEN p_key=''oteryn:item.tibia.i11590'' THEN ARRAY[500000]::BIGINT[]');

    body := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    anchor := 'IN (''oteryn:item.tibia.i11589'',';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Heoni plain corpse provenance layout changed';
    END IF;
    EXECUTE replace(body, anchor, anchor || '''oteryn:item.tibia.i11590'',');
END
$heoni$;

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

-- Each saved World occurrence admits one escort and at most one return.
CREATE TABLE game_world_change_escort_actions (
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    change_key TEXT NOT NULL CHECK (octet_length(change_key) BETWEEN 1 AND 128),
    returned BOOLEAN NOT NULL,
    character_id UUID NOT NULL,
    cause_id UUID NOT NULL,
    cause_ordinal NUMERIC(20,0) NOT NULL CHECK (cause_ordinal BETWEEN 1 AND 18446744073709551615),
    transition_key TEXT NOT NULL,
    item_instance_id UUID REFERENCES game_item_instances(item_instance_id),
    proof BYTEA,
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    PRIMARY KEY (world_id, reset_epoch, change_key, returned),
    UNIQUE (character_id, cause_id, cause_ordinal, transition_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_change_days(world_id, reset_epoch),
    FOREIGN KEY (character_id, cause_id, cause_ordinal, transition_key)
        REFERENCES game_character_quest_receipts(character_id, cause_id, cause_ordinal, transition_key)
        DEFERRABLE INITIALLY DEFERRED,
    CHECK ((returned AND item_instance_id IS NULL AND proof IS NULL)
        OR (NOT returned AND item_instance_id IS NOT NULL AND octet_length(proof) BETWEEN 1 AND 16384 AND proof IS NOT NULL))
);
CREATE INDEX game_world_change_escort_item ON game_world_change_escort_actions(item_instance_id);
CREATE TRIGGER game_world_change_escort_immutable
    BEFORE UPDATE OR DELETE ON game_world_change_escort_actions
    FOR EACH ROW EXECUTE FUNCTION game_world_reset_history_immutable();
CREATE TRIGGER game_world_change_escort_no_truncate
    BEFORE TRUNCATE ON game_world_change_escort_actions
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();
CREATE FUNCTION game_world_change_escort_complete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.created_xact_id <> pg_current_xact_id() OR NOT EXISTS (
        SELECT 1 FROM game_character_quest_receipts q
        WHERE (q.character_id,q.cause_id,q.cause_ordinal,q.transition_key) =
              (NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
          AND q.created_xact_id = pg_current_xact_id() AND q.cause_kind = 'command'
    ) THEN
        RAISE EXCEPTION 'World escort lacks its atomic quest receipt' USING ERRCODE='23514';
    END IF;
    IF NEW.returned AND NOT EXISTS (
        SELECT 1 FROM game_world_change_escort_actions a
        WHERE (a.world_id,a.reset_epoch,a.change_key,a.character_id) =
              (NEW.world_id,NEW.reset_epoch,NEW.change_key,NEW.character_id)
          AND NOT a.returned
    ) THEN
        RAISE EXCEPTION 'World escort return must match its claimant' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_world_change_escort_complete
    AFTER INSERT ON game_world_change_escort_actions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_world_change_escort_complete();
DO $migration$ BEGIN
    EXECUTE format('ALTER FUNCTION game_world_change_escort_complete() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
REVOKE ALL ON FUNCTION game_world_change_escort_complete() FROM PUBLIC;
REVOKE ALL ON game_world_change_escort_actions FROM PUBLIC;
GRANT SELECT, INSERT ON game_world_change_escort_actions TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_escort_actions TO oteryn_game_control;

ALTER TABLE game_world_change_counters DROP CONSTRAINT game_world_change_counters_change_key_check;
ALTER TABLE game_world_change_counters ADD CONSTRAINT game_world_change_counters_change_key_check
 CHECK(change_key IN ('deeplings','demon_wars','fire_from_the_earth','hive_born','nimmersatts_lair','overhunting','poacher_caves','roshamuul','the_fire_feathered_serpent','the_mage_s_tower','their_masters_voice','thornfire'));

INSERT INTO game_world_change_counters(world_id,change_key,reset_epoch,state)
 SELECT world_id,'nimmersatts_lair',reset_epoch,
 jsonb_build_object('epoch',reset_epoch,'entered_epoch',reset_epoch,'stage',0,'phase_version',1,'credit_generation',1,'revision',1,'counts',jsonb_build_array(0,0,0),'condition',false,'deadline_ms',NULL)
 FROM game_world_reset_active
 ON CONFLICT DO NOTHING;
