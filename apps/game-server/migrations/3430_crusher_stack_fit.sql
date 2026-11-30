-- A Crusher output may add its full yield to a plain, carried fragment stack.
-- Extend the existing receipt and guard functions. Their grants stay in place.
DO $migration$
DECLARE
    admit TEXT := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    complete TEXT := pg_get_functiondef('game_item_craft_complete(uuid)'::regprocedure);
    guard TEXT := pg_get_functiondef('game_item_instance_guard()'::regprocedure);
    proven TEXT := pg_get_functiondef('game_item_instance_change_proven()'::regprocedure);
    anchor TEXT;
    arm TEXT;
    begin_at INT;
BEGIN
    IF strpos(admit,'stack_before')>0 AND strpos(complete,'stack_before')>0
       AND strpos(guard,'stack_before')>0 AND strpos(proven,'stack_before')>0 THEN
        RETURN;
    END IF;
    IF strpos(admit,'stack_before')>0 OR strpos(complete,'stack_before')>0
       OR strpos(guard,'stack_before')>0 OR strpos(proven,'stack_before')>0 THEN
        RAISE EXCEPTION 'partial Crusher stack proof';
    END IF;

    anchor := 'FOR o IN SELECT value FROM jsonb_array_elements(NEW.outputs) LOOP';
    IF strpos(admit,anchor)=0 THEN RAISE EXCEPTION 'missing craft output admission'; END IF;
    arm := $arm$
        IF o ? 'stack_before' THEN
            IF NEW.recipe<>'oteryn:gem-atelier.crush' OR NOT NEW.consume_source
               OR NEW.ingredient_item_instance_id IS NOT NULL OR jsonb_array_length(NEW.outputs)<>1
               OR o ?| ARRAY['ground','nested_parent']
               OR COALESCE(o->>'key','') NOT IN ('oteryn:item.tibia.i46625','oteryn:item.tibia.i46626')
               OR NOT COALESCE((o->>'count')::bigint BETWEEN 1 AND 8,FALSE)
               OR NOT EXISTS (
                   SELECT 1 FROM game_item_instances n
                   JOIN game_item_container_entries e USING(item_instance_id,world_id)
                   JOIN game_item_container_slots b USING(character_id,world_id)
                   WHERE n.item_instance_id=(o->>'item')::uuid AND n.item_instance_id<>NEW.source_item_instance_id
                   AND n.world_id=NEW.world_id AND n.lifecycle=1 AND n.definition_family='Item'
                   AND n.definition_production_key=o->>'key' AND n.definition_revision_ref=o->>'revision'
                   AND n.quantity BETWEEN 1 AND 100-(o->>'count')::bigint AND to_jsonb(n)=o->'stack_before'
                   AND e.character_id=NEW.character_id AND e.parent_item_instance_id=NEW.parent_item_instance_id
                   AND b.item_instance_id=e.parent_item_instance_id AND e.placement_ordinal=(o->>'ordinal')::numeric
                   AND to_jsonb(e)=o->'stack_location'
                   AND NOT EXISTS(SELECT 1 FROM game_item_keys WHERE item_instance_id=n.item_instance_id)
                   AND NOT EXISTS(SELECT 1 FROM game_item_timed_states WHERE item_instance_id=n.item_instance_id)
                   AND NOT EXISTS(SELECT 1 FROM game_item_texts WHERE item_instance_id=n.item_instance_id)
                   AND NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id=n.item_instance_id)
                   AND NOT EXISTS(SELECT 1 FROM game_item_fluid_states WHERE item_instance_id=n.item_instance_id)
                   AND NOT EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=n.item_instance_id)
                   AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=n.item_instance_id)
                   FOR UPDATE OF n
               ) THEN
                RAISE EXCEPTION 'Crusher output requires a compatible carried stack' USING ERRCODE='23514';
            END IF;
            CONTINUE;
        END IF;
$arm$;
    EXECUTE replace(admit,anchor,anchor||arm);

    anchor := '(SELECT count(*) FROM game_item_instances WHERE minted_transaction_id=r.transaction_id)<>jsonb_array_length(r.outputs)';
    IF strpos(complete,anchor)=0 THEN RAISE EXCEPTION 'missing craft mint count'; END IF;
    complete := replace(complete,anchor,$arm$
        (SELECT count(*) FROM game_item_instances WHERE minted_transaction_id=r.transaction_id)<>
        (SELECT count(*) FROM jsonb_array_elements(r.outputs) AS output(value)
         WHERE NOT (output.value ? 'stack_before'))$arm$);
    anchor := '+(CASE WHEN r.ingredient_item_instance_id IS NULL THEN 0 ELSE 1 END)';
    IF strpos(complete,anchor)=0 THEN RAISE EXCEPTION 'missing craft mutation count'; END IF;
    complete := replace(complete,anchor,anchor||$arm$
        +(SELECT count(*) FROM jsonb_array_elements(r.outputs) AS output(value)
          WHERE output.value ? 'stack_before')$arm$);
    anchor := 'FOR o IN SELECT value FROM jsonb_array_elements(r.outputs) LOOP';
    IF strpos(complete,anchor)=0 THEN RAISE EXCEPTION 'missing craft output completion'; END IF;
    arm := $arm$
        IF o ? 'stack_before' THEN
            IF NOT EXISTS (
                SELECT 1 FROM game_item_instances n JOIN game_item_container_entries e USING(item_instance_id,world_id)
                WHERE n.item_instance_id=(o->>'item')::uuid AND n.world_id=r.world_id
                AND n.last_transaction_id=r.transaction_id
                AND n.quantity=(o->'stack_before'->>'quantity')::bigint+(o->>'count')::bigint
                AND (to_jsonb(n)-ARRAY['quantity','last_transaction_id'])=
                    ((o->'stack_before')-ARRAY['quantity','last_transaction_id'])
                AND to_jsonb(e)=o->'stack_location'
            ) THEN RAISE EXCEPTION 'incomplete Crusher stack output' USING ERRCODE='23514'; END IF;
            CONTINUE;
        END IF;
$arm$;
    EXECUTE replace(complete,anchor,anchor||arm);

    begin_at := regexp_instr(guard,'\mBEGIN\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'missing item mutation guard'; END IF;
    arm := $arm$
        IF TG_OP='UPDATE' AND EXISTS (
            SELECT 1 FROM game_item_craft_records r,LATERAL jsonb_array_elements(r.outputs) o
            WHERE r.transaction_id=NEW.last_transaction_id AND r.created_xact_id=pg_current_xact_id()
            AND r.recipe='oteryn:gem-atelier.crush' AND o->'stack_before'=to_jsonb(OLD)
            AND NEW.quantity=OLD.quantity+(o->>'count')::bigint
            AND (to_jsonb(NEW)-ARRAY['quantity','last_transaction_id'])=
                (to_jsonb(OLD)-ARRAY['quantity','last_transaction_id'])
        ) THEN RETURN NEW; END IF;
$arm$;
    EXECUTE overlay(guard placing E'BEGIN\n'||arm from begin_at for 5);

    begin_at := regexp_instr(proven,'\mBEGIN\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'missing item mutation proof'; END IF;
    arm := $arm$
        IF TG_OP='UPDATE' AND EXISTS (
            SELECT 1 FROM game_item_craft_records r,LATERAL jsonb_array_elements(r.outputs) o
            WHERE r.transaction_id=NEW.last_transaction_id AND r.created_xact_id=pg_current_xact_id()
            AND r.recipe='oteryn:gem-atelier.crush' AND o->'stack_before'=to_jsonb(OLD)
        ) THEN
            PERFORM game_item_craft_complete(NEW.last_transaction_id);
            RETURN NULL;
        END IF;
$arm$;
    EXECUTE overlay(proven placing E'BEGIN\n'||arm from begin_at for 5);
END $migration$;
