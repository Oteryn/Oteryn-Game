-- Keep the existing consume-transform admission, custody locks and audit envelope.
ALTER TABLE game_item_consume_transform_records ADD CONSTRAINT game_crystal_package_shape CHECK (
    recipe <> 'oteryn:bigfoot.unpack-crystal' OR (
        source_kind IN (1,3,4) AND NOT consume_source AND source_count=0
        AND secondary_item_instance_id=source_item_instance_id AND before_secondary=before_item
        AND (before_item->>'definition_family') IS NOT DISTINCT FROM 'Item'
        AND (before_item->>'definition_production_key') IS NOT DISTINCT FROM 'oteryn:item.tibia.i15802'
        AND (before_item->>'definition_revision_ref') IS NOT DISTINCT FROM 'definition-r1'
        AND before_item->'quantity' IS NOT DISTINCT FROM '1'::jsonb
        AND outputs='[]'::jsonb AND extra_inputs='[]'::jsonb
        AND effects='{"kind":"transform","after":"oteryn:item.tibia.i15801"}'::jsonb
        AND content_digest IS NOT NULL));

DO $migration$
DECLARE
    body TEXT;
    start_at INTEGER;
    marker TEXT := 'IF r.source_kind IN(3,4)';
BEGIN
    body := pg_get_functiondef('game_item_instance_guard()'::regprocedure);
    start_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF start_at=0 THEN RAISE EXCEPTION 'missing item instance guard'; END IF;
    EXECUTE overlay(body placing $guard$BEGIN
        IF TG_OP='UPDATE' AND NEW.definition_production_key='oteryn:item.tibia.i15801'
            AND EXISTS (SELECT 1 FROM game_item_consume_transform_records r
                WHERE r.recipe='oteryn:bigfoot.unpack-crystal' AND r.transaction_id=NEW.last_transaction_id
                  AND r.created_xact_id=pg_current_xact_id() AND r.source_item_instance_id=OLD.item_instance_id
                  AND r.before_item=to_jsonb(OLD))
        THEN
            IF (to_jsonb(NEW)-ARRAY['definition_production_key','last_transaction_id'])
                IS DISTINCT FROM (to_jsonb(OLD)-ARRAY['definition_production_key','last_transaction_id'])
            THEN RAISE EXCEPTION 'crystal package changed unrelated state' USING ERRCODE='23514'; END IF;
            NEW.state_revision := OLD.state_revision+1;
            RETURN NEW;
        END IF;
$guard$ from start_at for 5);

    body := pg_get_functiondef('game_item_consume_transform_complete(uuid)'::regprocedure);
    IF position(marker IN body)=0 THEN RAISE EXCEPTION 'missing extended item action completion'; END IF;
    EXECUTE replace(body, marker, $complete$
        IF r.recipe='oteryn:bigfoot.unpack-crystal' THEN
            SELECT * INTO i FROM game_item_instances WHERE item_instance_id=r.source_item_instance_id;
            IF r.created_xact_id<>pg_current_xact_id() OR to_jsonb(i) IS DISTINCT FROM
                (r.before_item || jsonb_build_object('definition_production_key','oteryn:item.tibia.i15801',
                    'last_transaction_id',r.transaction_id,'state_revision',(r.before_item->>'state_revision')::numeric+1))
                OR (CASE WHEN r.source_kind=1 THEN NOT EXISTS (
                    SELECT 1 FROM game_item_container_entries e JOIN game_item_container_slots b
                        ON b.character_id=e.character_id AND b.item_instance_id=e.parent_item_instance_id
                    WHERE e.item_instance_id=r.source_item_instance_id AND e.character_id=r.character_id
                        AND e.world_id=r.world_id AND to_jsonb(e)=r.source_location)
                    ELSE NOT game_item_action_custody_current(r) END)
                OR EXISTS (SELECT 1 FROM game_item_instances WHERE minted_transaction_id=r.transaction_id)
                OR (SELECT count(*) FROM game_item_instances WHERE last_transaction_id=r.transaction_id)<>1
                OR (SELECT count(*) FROM game_item_audit_outbox WHERE transaction_id=r.transaction_id)<>1
                OR NOT EXISTS (SELECT 1 FROM game_item_audit_outbox WHERE transaction_id=r.transaction_id
                    AND event_id=r.event_id AND item_instance_id=r.source_item_instance_id
                    AND occurred_at=r.occurred_at AND envelope_sha256=r.envelope_sha256
                    AND created_xact_id=pg_current_xact_id() AND transaction_ordinal=1 AND transaction_count=1
                    AND publication_state=1 AND published_at IS NULL)
            THEN RAISE EXCEPTION 'crystal package requires exact transform, custody and audit' USING ERRCODE='23514'; END IF;
            RETURN;
        END IF;
$complete$ || marker);
END $migration$;
