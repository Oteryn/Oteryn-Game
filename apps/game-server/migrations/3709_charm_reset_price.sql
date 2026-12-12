-- Tibia news #8140 prices only levels above 100. Keep the existing projection
-- and entitlement proof, including the 25% Charm Expansion discount.
CREATE OR REPLACE FUNCTION game_character_charm_reset_proven() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.command_kind=4 AND (
   EXISTS(SELECT 1 FROM game_character_charm_unlocks WHERE character_id=NEW.character_id AND committed_character_revision<=NEW.committed_character_revision)
   OR EXISTS(SELECT 1 FROM game_character_charm_assignments WHERE character_id=NEW.character_id AND committed_character_revision<=NEW.committed_character_revision)
   OR NEW.fee_gold_units IS DISTINCT FROM (
     SELECT (100000 + greatest(NEW.level_before - 100, 0) * 11000)
       * CASE WHEN EXISTS(SELECT 1 FROM game_character_charm_expansions WHERE character_id=NEW.character_id) THEN 75 ELSE 100 END / 100
   )
 ) THEN RAISE EXCEPTION 'Charm reset must clear projections and pay its exact fee' USING ERRCODE='23514'; END IF;
 RETURN NULL;
END $$;
