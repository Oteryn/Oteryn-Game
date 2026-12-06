-- Only equipment positions change. Atelier inventory, Wheel allocations and existing
-- receipts retain their original identities and values. The previous receipt is projected
-- through the same conversion as the current board when a new receipt extends its chain.
CREATE OR REPLACE FUNCTION game_wheel_winter_vessel_quality(slot_index INT) RETURNS TEXT
 LANGUAGE sql IMMUTABLE STRICT AS $$
 SELECT (ARRAY['Lesser','Regular','Greater','Lesser','Greater','Regular','Greater','Greater'])[slot_index + 1]
$$;

CREATE OR REPLACE FUNCTION game_wheel_winter_vessels(cells JSONB) RETURNS JSONB
 LANGUAGE plpgsql IMMUTABLE STRICT AS $$
DECLARE
 slots JSONB := '[null,null,null,null,null,null,null,null]';
 old_slot INT; new_slot INT;
BEGIN
 IF jsonb_typeof(cells) <> 'array' OR jsonb_array_length(cells) NOT IN (8,12) THEN
  RAISE EXCEPTION 'expected a Wheel vessel layout' USING ERRCODE='23514';
 END IF;
 IF jsonb_array_length(cells)=8 THEN RETURN cells; END IF;
 FOR old_slot IN 0..11 LOOP
  CONTINUE WHEN cells->old_slot='null'::jsonb;
  FOR new_slot IN 0..7 LOOP
   IF slots->new_slot='null'::jsonb AND game_wheel_gem_vessel_quality(old_slot)=game_wheel_winter_vessel_quality(new_slot) THEN
    slots:=jsonb_set(slots,ARRAY[new_slot::text],cells->old_slot);
    EXIT;
   END IF;
  END LOOP;
 END LOOP;
 RETURN slots;
END $$;

ALTER TABLE game_character_wheel_vessels DROP CONSTRAINT game_wheel_vessels_slots;
ALTER TABLE game_character_wheel_vessels DISABLE TRIGGER game_wheel_vessels_consistent;
UPDATE game_character_wheel_vessels SET vessels=game_wheel_winter_vessels(vessels)
 WHERE jsonb_array_length(vessels)=12;
ALTER TABLE game_character_wheel_vessels ENABLE TRIGGER game_wheel_vessels_consistent;
ALTER TABLE game_character_wheel_vessels ADD CONSTRAINT game_wheel_vessels_slots
 CHECK(jsonb_typeof(vessels)='array' AND jsonb_array_length(vessels)=8);

ALTER TABLE game_character_wheel_receipts
 ALTER COLUMN gem_vessels_before SET DEFAULT '[null,null,null,null,null,null,null,null]',
 ALTER COLUMN gem_vessels_after SET DEFAULT '[null,null,null,null,null,null,null,null]';
ALTER TABLE game_character_wheel_receipts DROP CONSTRAINT game_wheel_gem_vessel_vectors;
ALTER TABLE game_character_wheel_receipts ADD CONSTRAINT game_wheel_gem_vessel_vectors CHECK(
 (gem_vessels_before IS NULL AND gem_vessels_after IS NULL)
 OR (jsonb_typeof(gem_vessels_before)='array' AND jsonb_typeof(gem_vessels_after)='array'
     AND jsonb_array_length(gem_vessels_before) IN (8,12)
     AND jsonb_array_length(gem_vessels_after)=jsonb_array_length(gem_vessels_before)));

CREATE OR REPLACE FUNCTION game_wheel_vessels_guard() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE current_vessels JSONB; previous JSONB; atelier_state JSONB; vessel JSONB; slot_index INT; gem JSONB;
 empty CONSTANT JSONB:='[null,null,null,null,null,null,null,null]';
BEGIN
 SELECT vessels INTO current_vessels FROM game_character_wheel_vessels WHERE character_id=NEW.character_id;
 IF TG_TABLE_NAME='game_character_wheel_receipts' THEN
  SELECT state_json INTO atelier_state FROM game_character_atelier_state WHERE character_id=NEW.character_id;
  SELECT game_wheel_winter_vessels(coalesce(r.gem_vessels_after,game_wheel_gem_vessels_from_legacy(r.vessels_after,atelier_state)))
    INTO previous FROM game_character_wheel_receipts r
   WHERE r.character_id=NEW.character_id AND r.after_wheel_revision=NEW.before_wheel_revision;
  IF jsonb_array_length(NEW.gem_vessels_after) IS DISTINCT FROM 8
    OR NEW.gem_vessels_before IS DISTINCT FROM coalesce(previous,empty)
    OR coalesce(current_vessels,empty) IS DISTINCT FROM NEW.gem_vessels_after THEN
   RAISE EXCEPTION 'Wheel vessel receipt chain mismatch' USING ERRCODE='23514';
  END IF;
  IF (SELECT count(*) FROM jsonb_array_elements(NEW.gem_vessels_after) e WHERE e.value<>'null'::jsonb)
    <>(SELECT count(DISTINCT e.value) FROM jsonb_array_elements(NEW.gem_vessels_after) e WHERE e.value<>'null'::jsonb) THEN
   RAISE EXCEPTION 'a gem fills at most one Gem Vessel' USING ERRCODE='23514';
  END IF;
  FOR slot_index IN 0..7 LOOP
   vessel:=NEW.gem_vessels_after->slot_index;
   IF vessel<>'null'::jsonb AND vessel IS DISTINCT FROM NEW.gem_vessels_before->slot_index THEN
    IF game_wheel_gem_key(vessel) IS NULL THEN
     RAISE EXCEPTION 'invalid vessel identity' USING ERRCODE='23514';
    END IF;
    gem:=atelier_state->'gems'->game_wheel_gem_key(vessel);
    IF gem IS NULL OR gem->>'quality' IS DISTINCT FROM game_wheel_winter_vessel_quality(slot_index)
      OR gem->>'ruleset_revision' IS DISTINCT FROM NEW.wheel_ruleset_revision THEN
     RAISE EXCEPTION 'vessel gem must belong to this Character, slot quality and ruleset' USING ERRCODE='23514';
    END IF;
   END IF;
  END LOOP;
 ELSE
  IF NOT EXISTS(SELECT 1 FROM game_character_wheel_receipts r WHERE r.character_id=NEW.character_id
    AND r.wheel_occurrence_id=NEW.last_wheel_occurrence_id AND r.gem_vessels_after=NEW.vessels
    AND r.created_xact_id=pg_current_xact_id()) THEN
   RAISE EXCEPTION 'vessels require same-transaction Wheel receipt' USING ERRCODE='23514';
  END IF;
 END IF;
 RETURN NULL;
END $$;
DO $$ BEGIN
 EXECUTE format('ALTER FUNCTION game_wheel_winter_vessels(JSONB) SET search_path=pg_catalog,%I,pg_temp', current_schema());
 EXECUTE format('ALTER FUNCTION game_wheel_winter_vessel_quality(INT) SET search_path=pg_catalog,%I,pg_temp', current_schema());
 EXECUTE format('ALTER FUNCTION game_wheel_vessels_guard() SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $$;
REVOKE ALL ON FUNCTION game_wheel_winter_vessels(JSONB),game_wheel_winter_vessel_quality(INT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_wheel_winter_vessels(JSONB),game_wheel_winter_vessel_quality(INT) TO oteryn_game_runtime;
