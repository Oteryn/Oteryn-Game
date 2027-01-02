-- A secondary quest can finish on a command whose primary quest owns the
-- reward. The existing deferred participant guard checks the exact source
-- plan, character, command, tracks and revision in the issuing transaction.
-- Later state updates must retain the original immutable completion proof.
DO $migration$
DECLARE
    body text := pg_get_functiondef('game_character_quest_state_guard()'::regprocedure);
    anchor CONSTANT text := 'AND r.quest_key=NEW.quest_key AND r.completes)';
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing quest state completion receipt guard';
    END IF;
    EXECUTE replace(body, anchor, anchor || $proof$
            AND NOT EXISTS (
                SELECT 1 FROM game_quest_reward_participants p
                WHERE p.character_id = NEW.character_id
                  AND p.quest_key = NEW.quest_key
                  AND p.pinned_content_revision = NEW.pinned_content_revision
                  AND p.definition_hash = NEW.definition_hash
                  AND p.committed_character_revision = NEW.completed_character_revision
                  AND p.plan->'completes' = 'true'::jsonb
            )$proof$);
END $migration$;
