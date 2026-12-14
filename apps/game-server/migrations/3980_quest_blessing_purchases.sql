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
