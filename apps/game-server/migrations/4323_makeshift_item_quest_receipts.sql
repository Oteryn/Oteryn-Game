-- Native outfit unlocks retain their existing item-action and achievement guards.
-- Bind the follow-up quest receipt to the committed cosmetic use and its Character.
-- The immutable consume records also serve as the admission recovery source.
CREATE INDEX game_makeshift_pending_consumes
    ON game_item_consume_transform_records (character_id, occurred_at, game_session_id, command_id)
    WHERE consume_source AND effects->>'kind' = 'cosmetic'
      AND recipe IN ('oteryn:item-cosmetic.i27655.v1', 'oteryn:item-cosmetic.i27656.v1', 'oteryn:item-cosmetic.i27657.v1');

CREATE FUNCTION game_makeshift_item_quest_proven(expected_character UUID, expected_session UUID, expected_command NUMERIC, expected_transition TEXT)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_item_consume_transform_records i
        WHERE i.character_id = expected_character AND i.game_session_id = expected_session
          AND i.command_id = expected_command
          AND i.consume_source AND i.effects->>'kind' = 'cosmetic'
          AND CASE expected_transition
              WHEN 'oteryn:quest-transition/makeshift-base-use' THEN
                  i.recipe = 'oteryn:item-cosmetic.i27655.v1'
              WHEN 'oteryn:quest-transition/makeshift-final-use' THEN
                  i.recipe IN ('oteryn:item-cosmetic.i27656.v1', 'oteryn:item-cosmetic.i27657.v1')
                  AND i.effects->'cosmetic'->'achievements' ? 'oteryn:achievement/cobbled_and_patched'
              ELSE FALSE
          END
    );
$$;

CREATE FUNCTION game_makeshift_item_quest_receipt_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.cause_kind <> 'use'
       OR NEW.quest_key <> 'oteryn:quest.makeshift_warrior_outfits_quest'
       OR NEW.completes <> (NEW.transition_key = 'oteryn:quest-transition/makeshift-final-use')
       OR NEW.track_keys IS DISTINCT FROM ARRAY['oteryn:quest-progress/quest/makeshift_warrior/qualification']
       OR NEW.values_after[1] IS DISTINCT FROM (CASE WHEN NEW.completes THEN 3 ELSE 2 END)
       OR NOT game_makeshift_item_quest_proven(NEW.character_id, NEW.cause_id, NEW.cause_ordinal, NEW.transition_key)
    THEN
        RAISE EXCEPTION 'Makeshift apprenticeship requires a matching committed cosmetic use'
            USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;

DO $migration$
BEGIN
    EXECUTE format('ALTER FUNCTION game_makeshift_item_quest_proven(uuid,uuid,numeric,text) SET search_path=pg_catalog,%I,pg_temp', current_schema());
    EXECUTE format('ALTER FUNCTION game_makeshift_item_quest_receipt_guard() SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $migration$;
REVOKE ALL ON FUNCTION game_makeshift_item_quest_proven(UUID,UUID,NUMERIC,TEXT),
    game_makeshift_item_quest_receipt_guard() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_makeshift_item_quest_proven(UUID,UUID,NUMERIC,TEXT) TO oteryn_game_runtime;

CREATE CONSTRAINT TRIGGER game_makeshift_item_quest_receipt_consistent
    AFTER INSERT ON game_character_quest_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.transition_key IN (
        'oteryn:quest-transition/makeshift-base-use', 'oteryn:quest-transition/makeshift-final-use'
    )) EXECUTE FUNCTION game_makeshift_item_quest_receipt_guard();
