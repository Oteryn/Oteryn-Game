-- Preserve store kits and historical completion kits. A staged kit must
-- match its own immutable command receipt as well as the exact mint spec.
DO $migration$
DECLARE
    body TEXT;
    old_join CONSTANT TEXT := ' ) AS claim(quest_key,target_key) ON claim.quest_key=q.quest_key';
    old_check CONSTANT TEXT := 'AND q.created_xact_id=m.created_xact_id AND q.completes';
BEGIN
    SELECT pg_get_functiondef('game_house_quest_furniture_target(uuid)'::regprocedure)
        INTO STRICT body;
    IF strpos(body,old_join)=0 OR strpos(body,old_check)=0 THEN
        RAISE EXCEPTION 'missing quest kit provenance check';
    END IF;
    body := replace(body, old_join, $new$ ,('oteryn:quest.golden_outfits_quest','oteryn:item.tibia.i31510')
 ) AS claim(quest_key,target_key) ON claim.quest_key=q.quest_key
 AND CASE WHEN claim.target_key='oteryn:item.tibia.i31510' THEN
     NOT q.completes AND q.transition_key IN (
        'oteryn:quest-reward/l10-golden-base',
        'oteryn:quest-reward/questpc7-commission-golden-base-emperor_kruzak',
        'oteryn:quest-reward/questpc7-commission-golden-base-queen_eloise',
        'oteryn:quest-reward/questpc7-golden-base')
     ELSE q.completes END$new$);
    EXECUTE replace(body, old_check, 'AND q.created_xact_id=m.created_xact_id');
END $migration$;
