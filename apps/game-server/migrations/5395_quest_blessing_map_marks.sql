-- Like 5323, a single quest command may publish several numbered crosses.
-- A blessing's existing purchase/stage proof replaces the dialogue reward
-- plan. The live-session row guard and 3980's fee and successor checks stay.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_map_mark_complete()'::regprocedure);
    anchor CONSTANT TEXT := '        IF NOT EXISTS (SELECT 1 FROM game_quest_reward_sources s';
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'quest map mark completion has an unknown body';
    END IF;
    EXECUTE replace(body,anchor,$proof$        IF NEW.source_key ~ '^oteryn:quest-reward/.+/mark-[1-9]$' AND EXISTS (
            SELECT 1 FROM game_character_quest_receipts r
            JOIN (
                SELECT character_id,command_session_id,command_id,quest_transition_key,
                       committed_character_revision,created_xact_id
                  FROM game_character_npc_purchase_receipts
                 WHERE quest_transition_key IS NOT NULL AND blessing_key IS NOT NULL
                UNION ALL
                SELECT character_id,command_session_id,command_id,quest_transition_key,
                       committed_character_revision,created_xact_id
                  FROM game_character_npc_stage_receipts
                 WHERE quest_transition_key IS NOT NULL AND service_key IS NOT NULL
            ) p ON p.character_id=r.character_id
               AND p.command_session_id=r.cause_id AND p.command_id=r.cause_ordinal
               AND p.quest_transition_key=r.transition_key
               AND p.committed_character_revision=r.committed_character_revision
               AND p.created_xact_id=r.created_xact_id
            WHERE r.character_id=NEW.character_id AND r.cause_kind='command'
              AND r.transition_key=regexp_replace(NEW.source_key,'/mark-[1-9]$','')
              AND r.quest_key=NEW.quest_key
              AND r.committed_character_revision=NEW.committed_character_revision
              AND r.created_xact_id=pg_current_xact_id()) THEN
            RETURN NEW;
        END IF;
$proof$ || anchor);
END $migration$;
