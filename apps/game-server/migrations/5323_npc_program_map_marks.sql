-- An NPC dialogue rule may put marks on the personal map (Crystal palimuth.lua:79-91 sets four).
-- Each mark keeps the key of its rule and its place in it: `<rule key>/mark-<n>`. The dialogue
-- receipt of the same transaction is its source.
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_quest_map_mark_row_guard()'::regprocedure);
    old := 'r.transition_key=NEW.source_key';
    new := 'r.transition_key IN (NEW.source_key, regexp_replace(NEW.source_key,''/mark-[1-9]$'',''''))';
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'quest map mark row guard has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);

    body := pg_get_functiondef('game_quest_map_mark_complete()'::regprocedure);
    old := '        IF NOT EXISTS (SELECT 1 FROM game_quest_reward_sources s';
    new := $new$        IF NEW.source_key ~ '^oteryn:quest-npc/.*/mark-[1-9]$' AND EXISTS (
            SELECT 1 FROM game_quest_npc_program_receipts p
            JOIN game_character_quest_receipts r ON r.character_id=p.character_id
              AND r.cause_kind='command' AND r.cause_id=p.game_session_id
              AND r.cause_ordinal=p.command_id AND r.transition_key=p.transition_key
            WHERE p.character_id=NEW.character_id
              AND p.transition_key=regexp_replace(NEW.source_key,'/mark-[1-9]$','')
              AND r.quest_key=NEW.quest_key
              AND r.committed_character_revision=NEW.committed_character_revision
              AND r.created_xact_id=pg_current_xact_id()) THEN
            RETURN NEW;
        END IF;
$new$ || old;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'quest map mark completion has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
