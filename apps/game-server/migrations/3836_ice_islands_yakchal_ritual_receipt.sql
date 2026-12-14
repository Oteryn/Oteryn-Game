-- Awakening Yakchal starts a shared Channel ritual without changing quest tracks.
-- Admit its exact empty Use receipt and require the selected starlight proof of the
-- same transaction: the consumed branch's BURN, or the retained branch's tool read.
DO $migration$
DECLARE
    predicate TEXT;
    body TEXT;
    needle CONSTANT TEXT := 'IF cardinality(NEW.track_keys)<>0 OR NEW.completes THEN RETURN NULL; END IF;';
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT predicate FROM pg_constraint
    WHERE conrelid = 'game_character_quest_receipts'::regclass
      AND conname = 'game_character_quest_receipt_effects_shape';
    ALTER TABLE game_character_quest_receipts DROP CONSTRAINT game_character_quest_receipt_effects_shape;
    EXECUTE 'ALTER TABLE game_character_quest_receipts ADD CONSTRAINT game_character_quest_receipt_effects_shape CHECK (('
        || predicate || $shape$) OR (
            transition_key = 'oteryn:quest-callback/ice-islands/awaken-yakchal'
            AND quest_key = 'oteryn:quest.the_ice_islands_quest' AND cause_kind = 'use'
            AND NOT completes AND cardinality(track_keys) = 0
            AND cardinality(values_before) = 0 AND cardinality(values_after) = 0
            AND level_after = level_before AND experience_after = experience_before))$shape$;

    body := pg_get_functiondef('game_quest_reward_value_only_complete()'::regprocedure);
    IF (length(body) - length(replace(body, needle, ''))) / length(needle) <> 1 THEN
        RAISE EXCEPTION 'missing or ambiguous canonical value-only quest guard';
    END IF;
    body := replace(body, needle, needle || $arm$
    IF NEW.transition_key = 'oteryn:quest-callback/ice-islands/awaken-yakchal' THEN
        IF NEW.quest_key = 'oteryn:quest.the_ice_islands_quest' AND NEW.cause_kind = 'use'
           AND NEW.created_xact_id = pg_current_xact_id()
           AND NEW.level_after = NEW.level_before AND NEW.experience_after = NEW.experience_before
           AND (EXISTS (
                SELECT 1 FROM game_quest_callback_consumptions p
                CROSS JOIN LATERAL (SELECT convert_from(p.proof, 'UTF8')::jsonb AS data) proof
                WHERE p.character_id = NEW.character_id AND p.cause_id = NEW.cause_id
                  AND p.cause_ordinal = NEW.cause_ordinal AND p.transition_key = NEW.transition_key
                  AND p.created_xact_id = pg_current_xact_id()
                  AND p.quantity = 1 AND p.replacement IS NULL
                  AND p.location_kind IN ('container', 'nested', 'backpack', 'equipment')
                  AND p.before_item->>'definition_family' = 'Item'
                  AND p.before_item->>'definition_production_key' = 'oteryn:item.tibia.i3249'
                  AND proof.data #>> '{callback,key}' = NEW.transition_key
                  AND proof.data #>> '{callback,quest}' = NEW.quest_key
                  AND proof.data #>> '{callback,trigger}' = 'use'
                  AND proof.data #>> '{callback,requires_world_admission}' = 'true'
                  AND proof.data #>> '{callback,item_on_target,selected_instance}' = 'true'
                  AND jsonb_typeof(proof.data #> '{callback,effects,shared_ritual}') = 'object'
                  AND proof.data #> '{context,selected_tool,source}' = to_jsonb(ARRAY(
                      SELECT get_byte(uuid_send(p.item_instance_id), byte)
                      FROM generate_series(0, 15) AS bytes(byte) ORDER BY byte
                  ))
           ) OR EXISTS (
                SELECT 1 FROM game_quest_world_tool_reads r
                WHERE r.character_id = NEW.character_id AND r.cause_id = NEW.cause_id
                  AND r.cause_ordinal = NEW.cause_ordinal AND r.transition_key = NEW.transition_key
                  AND r.created_xact_id = pg_current_xact_id()
                  AND convert_from(r.proof, 'UTF8')::jsonb #>> '{callback,item_on_target,item}'
                      = 'oteryn:item.tibia.i3249'
                  AND jsonb_typeof(convert_from(r.proof, 'UTF8')::jsonb
                      #> '{callback,effects,shared_ritual}') = 'object'
           ))
        THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'Yakchal awakening lacks same-transaction selected starlight' USING ERRCODE = '23514';
    END IF;
$arm$);
    EXECUTE body;
END $migration$;
