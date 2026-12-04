-- 6214 fee receipts use the same Character-local occurrence as Atelier.
-- Other fee kinds retain their existing global cause key.
CREATE UNIQUE INDEX game_item_fee_burns_cause_scope
 ON game_item_fee_burns (cause_kind,cause_occurrence_id,(CASE WHEN cause_kind=483 THEN character_id END)) NULLS NOT DISTINCT;
ALTER TABLE game_item_fee_burns DROP CONSTRAINT game_item_fee_burns_cause_kind_cause_occurrence_id_key;

-- Paid offers have no expiry. Session, death and restart flows leave them in custody.
CREATE TABLE IF NOT EXISTS game_atelier_reshape_offers (
 offer_id UUID NOT NULL CHECK (game_character_is_uuid_v7(offer_id)),
 character_id UUID NOT NULL REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
 gem_id UUID NOT NULL,
 position SMALLINT NOT NULL CHECK (position BETWEEN 1 AND 3),
 current_modifier INTEGER NOT NULL CHECK (current_modifier BETWEEN 0 AND 65535),
 drawn_modifier INTEGER NOT NULL CHECK (drawn_modifier BETWEEN 0 AND 65535 AND drawn_modifier<>current_modifier),
 gem_snapshot JSONB NOT NULL,
 vessel_slot SMALLINT CHECK (vessel_slot BETWEEN 0 AND 7),
 resolution_id UUID NOT NULL UNIQUE DEFAULT game_character_uuid_v7(),
 resolved BOOLEAN NOT NULL DEFAULT false,
 PRIMARY KEY (character_id,offer_id),
 FOREIGN KEY(character_id,offer_id) REFERENCES game_character_atelier_receipts(character_id,occurrence)
  DEFERRABLE INITIALLY DEFERRED
);
CREATE UNIQUE INDEX IF NOT EXISTS game_atelier_one_pending_reshape ON game_atelier_reshape_offers(character_id) WHERE NOT resolved;
REVOKE ALL ON game_atelier_reshape_offers FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_atelier_reshape_offers TO oteryn_game_runtime;
GRANT SELECT ON game_atelier_reshape_offers TO oteryn_game_control;

ALTER TABLE game_character_atelier_receipts
 ADD COLUMN IF NOT EXISTS reshape_offer_id UUID,
 ADD CONSTRAINT game_atelier_resolution_once UNIQUE (character_id,reshape_offer_id),
 ADD CONSTRAINT game_atelier_resolution_offer_fk FOREIGN KEY (character_id,reshape_offer_id)
  REFERENCES game_atelier_reshape_offers(character_id,offer_id),
 DROP CONSTRAINT IF EXISTS game_character_atelier_receipts_kind_check,
 ADD CONSTRAINT game_character_atelier_receipts_kind_check
 CHECK(kind IN ('GEM_INIT','SET_LOCK','REVEAL','SWITCH_DOMAIN','DISMANTLE','GRADE_UP','RESHAPE','RESHAPE_KEEP','RESHAPE_TAKE')
   AND (reshape_offer_id IS NOT NULL)=(kind IN ('RESHAPE_KEEP','RESHAPE_TAKE')));

CREATE OR REPLACE FUNCTION game_atelier_reshape_offer_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='UPDATE' THEN
  IF OLD.resolved OR NOT NEW.resolved OR to_jsonb(NEW)-'resolved' IS DISTINCT FROM to_jsonb(OLD)-'resolved'
     OR NOT EXISTS (SELECT 1 FROM game_character_atelier_receipts r WHERE r.character_id=NEW.character_id
        AND r.reshape_offer_id=NEW.offer_id AND r.occurrence=NEW.resolution_id AND r.created_xact_id=pg_current_xact_id()) THEN
   RAISE EXCEPTION 'Atelier offer requires one same-transaction resolution' USING ERRCODE='23514';
  END IF;
 ELSIF NEW.resolved OR NOT EXISTS (SELECT 1 FROM game_character_atelier_receipts r
   WHERE r.character_id=NEW.character_id AND r.occurrence=NEW.offer_id AND r.kind='RESHAPE'
      AND r.created_xact_id=pg_current_xact_id()) THEN
  RAISE EXCEPTION 'Atelier offer requires its same-transaction paid reshape' USING ERRCODE='23514';
 END IF;
 RETURN NULL;
END $$;
DROP TRIGGER IF EXISTS game_atelier_reshape_offer_consistent ON game_atelier_reshape_offers;
CREATE CONSTRAINT TRIGGER game_atelier_reshape_offer_consistent AFTER INSERT OR UPDATE ON game_atelier_reshape_offers
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_atelier_reshape_offer_guard();
REVOKE ALL ON FUNCTION game_atelier_reshape_offer_guard() FROM PUBLIC;

-- Extend 2771's paid branch at the gem-change check. Its existing price,
-- material, item record and fee checks apply to both negotiated modes.
DO $guard$
DECLARE body TEXT; anchor TEXT;
BEGIN
 EXECUTE format('ALTER FUNCTION game_atelier_reshape_offer_guard() SET search_path=pg_catalog,%I,pg_temp',current_schema());
 -- Both writers hold the Character root lock before inserting the receipt.
 -- A paid offer already owns its occurrence in this transaction.
 body:=pg_get_functiondef('game_atelier_bind_assets()'::regprocedure);
 anchor:=' SELECT transaction_id INTO NEW.fee_transaction_id';
 IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'missing Atelier receipt asset binding'; END IF;
 body:=replace(body,anchor,$pending$
 IF NEW.kind='RESHAPE' AND EXISTS (
     SELECT 1 FROM game_atelier_reshape_offers
     WHERE character_id=NEW.character_id AND NOT resolved AND offer_id<>NEW.occurrence
 ) THEN
  RAISE EXCEPTION 'Atelier reshape blocked by a pending paid offer' USING ERRCODE='23514';
 END IF;
 SELECT transaction_id INTO NEW.fee_transaction_id$pending$);
 EXECUTE body;

 body:=pg_get_functiondef('game_atelier_assets_guard()'::regprocedure);
 IF position('expected_gems JSONB;' IN body)>0 THEN RETURN; END IF;
 anchor:='reshape_at INT;';
 IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'missing 2771 reshape declaration'; END IF;
 body:=replace(body,anchor,anchor || ' offer game_atelier_reshape_offers%ROWTYPE; expected_gems JSONB; gem_bytes JSONB; current_slot INT;');
 anchor:=' IF reshape_at IS NULL';
 IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'missing 2771 reshape check'; END IF;
 body:=replace(body,anchor,$paid$
 SELECT * INTO offer FROM game_atelier_reshape_offers WHERE character_id=a.character_id AND offer_id=a.occurrence;
 IF FOUND THEN
  gem_bytes:=to_jsonb(ARRAY(SELECT get_byte(uuid_send(offer.gem_id),i) FROM generate_series(0,15) i ORDER BY i));
  SELECT (c.ordinality-1)::int INTO current_slot FROM game_character_wheel_vessels w
    CROSS JOIN LATERAL jsonb_array_elements(w.vessels) WITH ORDINALITY c(value,ordinality)
    WHERE w.character_id=a.character_id AND c.value=gem_bytes;
  IF game_wheel_gem_key(gem_bytes) IS DISTINCT FROM offer.gem_snapshot->>'id'
    OR current_slot IS DISTINCT FROM offer.vessel_slot
    OR a.after_revision <> a.before_revision+1
    OR offer.position IS DISTINCT FROM reshape_at
    OR offer.gem_snapshot-'domain'-'vessel' IS DISTINCT FROM
        (before_state->'gems'->(offer.gem_snapshot->>'id'))-'domain'-'vessel'
    OR (offer.gem_snapshot->>'locked')::boolean IS DISTINCT FROM false
    OR offer.gem_snapshot->'mods'->(reshape_at-1) IS DISTINCT FROM to_jsonb(offer.current_modifier)
    OR (a.outcome_json-'revision'-'gems'-'grade_ruleset_revision',a.outcome_json->>'grade_ruleset_revision')
        IS DISTINCT FROM (before_state-'revision'-'gems'-'grade_ruleset_revision',before_state->>'grade_ruleset_revision')
    OR (SELECT jsonb_object_agg(e.key,e.value-'domain'-'vessel') FROM jsonb_each(a.outcome_json->'gems') e)
        IS DISTINCT FROM (SELECT jsonb_object_agg(e.key,e.value-'domain'-'vessel') FROM jsonb_each(before_state->'gems') e) THEN
   RAISE EXCEPTION 'Atelier paid offer must preserve the gem and match the paid position' USING ERRCODE='23514';
  END IF;
 ELSIF reshape_at IS NULL$paid$);
 anchor:=' ELSIF a.kind=''GRADE_UP'' THEN';
 IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'missing Atelier grade branch'; END IF;
 body:=replace(body,anchor,$resolution$
 ELSIF a.kind IN ('RESHAPE_KEEP','RESHAPE_TAKE') THEN
  SELECT * INTO STRICT offer FROM game_atelier_reshape_offers
   WHERE character_id=a.character_id AND offer_id=a.reshape_offer_id AND resolution_id=a.occurrence AND resolved;
  expected_gems:=before_state->'gems';
  IF a.kind='RESHAPE_TAKE' THEN
   gem_bytes:=to_jsonb(ARRAY(SELECT get_byte(uuid_send(offer.gem_id),i) FROM generate_series(0,15) i ORDER BY i));
   SELECT (c.ordinality-1)::int INTO current_slot FROM game_character_wheel_vessels w
     CROSS JOIN LATERAL jsonb_array_elements(w.vessels) WITH ORDINALITY c(value,ordinality)
     WHERE w.character_id=a.character_id AND c.value=gem_bytes;
   IF current_slot IS DISTINCT FROM offer.vessel_slot
      OR expected_gems->(offer.gem_snapshot->>'id') IS DISTINCT FROM offer.gem_snapshot THEN
    RAISE EXCEPTION 'Atelier reshape gem changed after the offer' USING ERRCODE='23514';
   END IF;
   expected_gems:=jsonb_set(expected_gems,ARRAY[offer.gem_snapshot->>'id','mods',(offer.position-1)::text],
       to_jsonb(offer.drawn_modifier),false);
  END IF;
  IF a.outcome_json->'gems' IS DISTINCT FROM expected_gems
    OR a.outcome_json-'revision'-'gems' IS DISTINCT FROM before_state-'revision'-'gems' THEN
   RAISE EXCEPTION 'Atelier resolution must preserve all but the chosen modifier' USING ERRCODE='23514';
  END IF;
  RETURN NULL;
 ELSIF a.kind='GRADE_UP' THEN$resolution$);
 EXECUTE body;
END $guard$;

-- Existing boards keep their legacy version. Every subsequent upsert must
-- supply a version so staging cannot replace a board and strip provenance.
ALTER TABLE game_character_task_boards
 ADD COLUMN body_version SMALLINT NOT NULL DEFAULT 1 CHECK (body_version IN (1,2));
ALTER TABLE game_character_task_boards ALTER COLUMN body_version DROP DEFAULT;
