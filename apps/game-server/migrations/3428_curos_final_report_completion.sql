-- The old final report granted the tome and advanced 4 -> 5. Keep its
-- immutable receipt and value plan as the evidence for historical completion.
CREATE VIEW game_curos_final_reports AS
SELECT r.character_id, r.quest_key, r.committed_character_revision,
       r.pinned_content_revision, r.definition_hash
FROM game_character_quest_receipts r
JOIN game_quest_reward_sources s USING (character_id, cause_id, cause_ordinal, transition_key)
WHERE r.quest_key = 'oteryn:quest.an_uneasy_alliance_quest'
  AND r.transition_key = 'oteryn:quest-reward/l2-alliance-finish'
  AND NOT r.completes
  AND r.track_keys = ARRAY['oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/questline']
  AND r.values_before = ARRAY[4]::bigint[] AND r.values_after = ARRAY[5]::bigint[]
  AND s.plan->'give'->>'item' = 'oteryn:item.tibia.i10217'
  AND s.plan->'give'->'count' = '1'::jsonb;

GRANT SELECT ON game_curos_final_reports TO oteryn_game_runtime;

DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_character_quest_state_guard()'::regprocedure);
    anchor CONSTANT TEXT := 'AND r.quest_key=NEW.quest_key AND r.completes)';
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing quest state completion receipt guard';
    END IF;
    EXECUTE replace(body, anchor, anchor || $proof$
            AND NOT EXISTS(SELECT 1 FROM game_curos_final_reports r
                WHERE r.character_id=NEW.character_id AND r.quest_key=NEW.quest_key
                  AND r.committed_character_revision=NEW.completed_character_revision
                  AND r.pinned_content_revision=NEW.pinned_content_revision
                  AND r.definition_hash=NEW.definition_hash)$proof$);
END $migration$;

-- Set only the missing completion pointer, including for Bazaar-frozen characters.
-- The deferred consistency guard checks the report before the table lock is released.
ALTER TABLE game_character_quest_states
    DISABLE TRIGGER game_character_quest_state_row_guard,
    DISABLE TRIGGER game_bazaar_frozen_character;

UPDATE game_character_quest_states s
SET completed_character_revision = r.committed_character_revision
FROM game_curos_final_reports r
WHERE s.character_id = r.character_id AND s.quest_key = r.quest_key
  AND s.pinned_content_revision = r.pinned_content_revision AND s.definition_hash = r.definition_hash
  AND s.completed_character_revision IS NULL;

SET CONSTRAINTS game_character_quest_state_consistent IMMEDIATE;
ALTER TABLE game_character_quest_states
    ENABLE TRIGGER game_character_quest_state_row_guard,
    ENABLE TRIGGER game_bazaar_frozen_character;
