-- Immutable receipt proof for the clean-capsule row of content/quests/carried-recipes.json.
-- This is an inventory conversion even though its source remains in custody.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor CONSTANT TEXT := 'ELSIF (NOT NEW.consume_source OR NEW.recipe=''oteryn:gathering.crystal'') AND NEW.recipe NOT IN (''oteryn:skinning.crystal'',''oteryn:fishing.corpse'') THEN';
    replacement CONSTANT TEXT := $craft$
    ELSIF NEW.recipe = 'oteryn:quest-craft/oramond/clean-capsule' THEN
        IF NEW.consume_source IS DISTINCT FROM FALSE
            OR NEW.before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i21767'
            OR NEW.before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
            OR NEW.ingredient_item_instance_id IS NULL
            OR NEW.ingredient_count IS DISTINCT FROM 1
            OR NEW.ingredient_consumed_quantity IS DISTINCT FROM 1
            OR NEW.ingredient_before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i21816'
            OR NEW.ingredient_before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
            OR jsonb_array_length(NEW.outputs) IS DISTINCT FROM 1
            OR NEW.outputs->0->>'key' IS DISTINCT FROM 'oteryn:item.tibia.i21814'
            OR NEW.outputs->0->>'revision' IS DISTINCT FROM 'definition-r1'
            OR NEW.outputs->0->>'count' IS DISTINCT FROM '1'
        THEN RAISE EXCEPTION 'capsule conversion requires one tainted capsule and the retained filled converter' USING ERRCODE='23514';
        END IF;
    $craft$;
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing retained craft admission';
    END IF;
    EXECUTE replace(body, anchor, replacement || anchor);
END $migration$;

-- Match the WorldUse claim constructed in reward_claim_mint/quest/claim.rs.
-- The timer belongs to this exact nozzle mint, including after a custody change.
DO $timer$
DECLARE
    body text := pg_get_functiondef('game_spell_item_temporal_schedule_proven()'::regprocedure);
    anchor text := 'IF NEW.definition_production_key=''oteryn:item.tibia.i4837'' THEN';
    fn text;
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing quest deadline admission';
    END IF;
    EXECUTE replace(body,anchor,$proof$
    IF NEW.definition_production_key='oteryn:item.tibia.i21187' THEN
        IF NEW.definition_family='Item' AND NEW.source_ordinal=1
            AND NEW.duration_millis=180000
            AND num_nonnulls(NEW.target_family,NEW.target_production_key,NEW.target_revision)=0
            AND EXISTS (
                SELECT 1 FROM game_reward_claim_mint_receipts r
                JOIN game_item_instances i USING(item_instance_id)
                WHERE r.transaction_id=NEW.source_transaction_id AND r.item_instance_id=NEW.item_instance_id
                  AND r.claim_production_key='oteryn:quest-world-use/'||encode(sha256(
                    convert_to('oteryn:quest-world-use:v1','UTF8')||decode('00','hex')||
                    uuid_send(r.character_id)||uuid_send(r.game_session_id)||
                    convert_to(r.command_id::text||':oteryn:quest-callback/oramond/cowcoa-nozzle','UTF8')
                  ),'hex')
                  AND r.claim_revision_ref='sha256:'||encode(NEW.content_digest,'hex')
                  AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                    =(NEW.definition_family,NEW.definition_production_key,NEW.definition_revision)
                  AND i.minted_transaction_id=r.transaction_id AND i.lifecycle=1 AND i.quantity=1
                  AND NEW.expires_at_unix_ms=r.occurred_at+NEW.duration_millis
                  AND r.created_xact_id=pg_current_xact_id() AND NEW.created_xact_id=pg_current_xact_id()
            ) THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'cup deadline requires its original nozzle mint' USING ERRCODE='23514';
    END IF;
$proof$ || anchor);

    -- Same terminal custody transitions as an ice sample (3131, 3597).
    FOREACH fn IN ARRAY ARRAY[
        'game_item_loop_line_admit()',
        'game_temple_scroll_capture(game_item_instances,uuid)',
        'game_temple_scroll_receipt_proven(game_spell_item_temporal_receipts)',
        'game_temple_scroll_expire_due(uuid,uuid,numeric,integer)',
        'game_character_inbox_remove()',
        'game_character_depot_remove()',
        'game_house_location_proven()',
        'game_item_corpse_entry_removal_proven()'
    ] LOOP
        body := pg_get_functiondef(fn::regprocedure);
        anchor := '''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'',''oteryn:item.tibia.i54267'')';
        IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
            RAISE EXCEPTION 'missing terminal timer predicate in %',fn;
        END IF;
        EXECUTE replace(body,anchor,left(anchor,-1)||',''oteryn:item.tibia.i21187'')');
    END LOOP;
END $timer$;
