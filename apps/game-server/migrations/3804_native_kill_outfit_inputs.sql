-- Native kills extend the existing carried consumption and equipment guards.
ALTER TABLE game_quest_callback_consumptions
    DROP CONSTRAINT game_quest_callback_consumptions_cause_ordinal_check,
    ADD CONSTRAINT game_quest_callback_consumptions_cause_ordinal_check
        CHECK (cause_ordinal BETWEEN 0 AND 18446744073709551615
            AND (cause_ordinal<>0 OR location_kind='equipment'));

CREATE FUNCTION game_quest_callback_kill_outfit_matches(
    consumption game_quest_callback_consumptions,
    receipt game_character_quest_receipts
) RETURNS BOOLEAN LANGUAGE SQL STABLE AS $body$
    SELECT receipt.cause_kind='creature_death'
        AND consumption.cause_ordinal=0 AND consumption.location_kind='equipment'
        AND consumption.quantity=1 AND consumption.replacement IS NULL
        AND jsonb_typeof(plan#>'{kill_outfit,consume_equipped}')='array'
        AND plan->>'grant'=(plan#>>'{kill_outfit,outfit,outfit}') || '/quest-grant/'
            || (plan#>>'{kill_outfit,outfit,addons}')
        AND EXISTS(SELECT 1 FROM jsonb_array_elements(plan#>'{kill_outfit,consume_equipped}') req
            WHERE req->>'slot'=consumption.before_location->>'slot'
                AND req->>'item'=consumption.before_item->>'definition_production_key')
        AND EXISTS(SELECT 1 FROM game_character_equipment_state s
            WHERE s.character_id=consumption.character_id
                AND s.last_transaction_id=consumption.transaction_id
                AND s.revision=(plan->>'equipment_revision')::numeric+1)
        AND NOT EXISTS(SELECT 1 FROM jsonb_array_elements(plan#>'{kill_outfit,consume_equipped}') req
            WHERE NOT EXISTS(SELECT 1 FROM game_quest_callback_consumptions c
                WHERE c.transaction_id=consumption.transaction_id
                    AND c.character_id=consumption.character_id
                    AND c.cause_id=consumption.cause_id AND c.cause_ordinal=0
                    AND c.transition_key=consumption.transition_key AND c.proof=consumption.proof
                    AND c.location_kind='equipment' AND c.quantity=1 AND c.replacement IS NULL
                    AND c.before_location->>'slot'=req->>'slot'
                    AND c.before_item->>'definition_production_key'=req->>'item'
                    AND c.created_xact_id=pg_current_xact_id()))
        AND EXISTS(SELECT 1 FROM game_character_roots ch
            JOIN game_account_appearance_unlocks u USING(account_id)
            JOIN game_account_appearance_unlock_receipts g USING(grant_occurrence_id,account_id,unlock_key)
            WHERE ch.character_id=consumption.character_id AND g.granting_character_id=ch.character_id
                AND g.unlock_key=plan->>'grant' AND g.source_kind='quest'
                AND g.content_revision='crystal-9f5a72c-quest-rewards-v1'
                AND g.source_event_id=convert_to('oteryn:quest-callback-outfit:v1','UTF8') || decode('00','hex')
                    || uuid_send(ch.character_id) || uuid_send(receipt.cause_id) || convert_to(g.unlock_key,'UTF8')
                AND g.xmin=pg_current_xact_id()::text::xid)
    FROM (SELECT convert_from(consumption.proof,'UTF8')::jsonb AS plan) proof
$body$;

DO $migration$
DECLARE definition TEXT; anchor TEXT; begin_at INT;
BEGIN
    definition:=pg_get_functiondef('game_quest_callback_complete()'::regprocedure);
    anchor:='r.cause_kind=''use''';
    IF (length(definition)-length(replace(definition,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'unexpected native kill carried completion guard';
    END IF;
    EXECUTE replace(definition,anchor,
        '(CASE WHEN NEW.cause_ordinal=0 THEN coalesce(game_quest_callback_kill_outfit_matches(NEW,r),false) ELSE r.cause_kind=''use'' END)');

    definition:=pg_get_functiondef('game_equipment_state_proven()'::regprocedure);
    begin_at:=regexp_instr(definition,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN
        RAISE EXCEPTION 'unexpected native kill equipment state guard';
    END IF;
    EXECUTE overlay(definition placing $arm$BEGIN
        IF NEW.combat_mode IS NOT DISTINCT FROM OLD.combat_mode
            AND EXISTS(SELECT 1 FROM game_quest_callback_consumptions c
                WHERE c.transaction_id=NEW.last_transaction_id
                    AND c.character_id=NEW.character_id AND c.cause_ordinal=0
                    AND c.location_kind='equipment' AND c.created_xact_id=pg_current_xact_id()
                    AND convert_from(c.proof,'UTF8')::jsonb->>'equipment_revision'=OLD.revision::text)
        THEN RETURN NULL; END IF;
    $arm$ from begin_at for 5);
    EXECUTE format('ALTER FUNCTION game_quest_callback_kill_outfit_matches(game_quest_callback_consumptions,game_character_quest_receipts) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

REVOKE ALL ON FUNCTION game_quest_callback_kill_outfit_matches(
    game_quest_callback_consumptions,game_character_quest_receipts) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_callback_kill_outfit_matches(
    game_quest_callback_consumptions,game_character_quest_receipts) TO oteryn_game_runtime;
