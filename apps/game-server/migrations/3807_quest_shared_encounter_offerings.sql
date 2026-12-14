-- A shared encounter offering buys a Channel contribution without changing quest tracks.
-- Admit empty effects only for this callback family and require its selected BURN proof.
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
            transition_key LIKE 'oteryn:quest-callback/shared-offering/%' AND cause_kind = 'use'
            AND NOT completes AND cardinality(track_keys) = 0
            AND cardinality(values_before) = 0 AND cardinality(values_after) = 0
            AND level_after = level_before AND experience_after = experience_before))$shape$;

    body := pg_get_functiondef('game_quest_reward_value_only_complete()'::regprocedure);
    IF (length(body) - length(replace(body, needle, ''))) / length(needle) <> 1 THEN
        RAISE EXCEPTION 'missing or ambiguous canonical value-only quest guard';
    END IF;
    body := replace(body, needle, needle || $arm$
    IF NEW.transition_key LIKE 'oteryn:quest-callback/shared-offering/%' THEN
        IF NEW.cause_kind = 'use' AND NEW.created_xact_id = pg_current_xact_id()
           AND NEW.level_after = NEW.level_before AND NEW.experience_after = NEW.experience_before
           AND EXISTS (
                SELECT 1 FROM game_quest_callback_consumptions p
                CROSS JOIN LATERAL (SELECT convert_from(p.proof, 'UTF8')::jsonb AS data) proof
                WHERE p.character_id = NEW.character_id AND p.cause_id = NEW.cause_id
                  AND p.cause_ordinal = NEW.cause_ordinal AND p.transition_key = NEW.transition_key
                  AND p.created_xact_id = pg_current_xact_id()
                  AND p.quantity = 1 AND p.replacement IS NULL
                  AND p.location_kind IN ('container', 'nested', 'backpack', 'equipment')
                  AND p.before_item->>'definition_family' = 'Item'
                  AND proof.data #>> '{callback,key}' = NEW.transition_key
                  AND proof.data #>> '{callback,quest}' = NEW.quest_key
                  AND proof.data #>> '{callback,trigger}' = 'use'
                  AND proof.data #>> '{callback,requires_world_admission}' = 'true'
                  AND proof.data #>> '{callback,item_on_target,selected_instance}' = 'true'
                  AND jsonb_typeof(proof.data #> '{callback,effects,encounter,timing,shared_offerings}') = 'object'
                  AND proof.data #> '{context,selected_tool,source}' = to_jsonb(ARRAY(
                      SELECT get_byte(uuid_send(p.item_instance_id), byte)
                      FROM generate_series(0, 15) AS bytes(byte) ORDER BY byte
                  ))
                  AND (proof.data #>> '{callback,item_on_target,item}' = p.before_item->>'definition_production_key'
                       OR (proof.data #> '{callback,item_on_target,alternatives}') ? (p.before_item->>'definition_production_key'))
           )
        THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'shared encounter offering lacks same-transaction selected input' USING ERRCODE = '23514';
    END IF;
$arm$);
    EXECUTE body;
END $migration$;
