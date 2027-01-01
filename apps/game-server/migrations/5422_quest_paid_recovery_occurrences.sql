-- Explorer Society replacement purchases explicitly request occurrence identity.
-- Their durable effect is a paid bag mint with an unchanged mission stage.
-- Preserve 1304's command, transaction and mint guards. Require the exact fee
-- receipt (its own completion trigger proves the burn) for the alternative proof.
DO $migration$
DECLARE
    body text := pg_get_functiondef('game_quest_reward_occurrence_complete()'::regprocedure);
    anchor text := 'NOT game_quest_reward_occurrence_effects_valid(NEW.plan,receipt.track_keys,receipt.values_before,receipt.values_after)';
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'quest occurrence proof layout changed';
    END IF;
    EXECUTE replace(body,anchor,'(' || anchor || $proof$
        AND NOT coalesce((
            receipt.quest_key = 'oteryn:quest.the_explorer_society_quest'
            AND NEW.transition_key LIKE 'oteryn:quest-reward/explorer-society/%/buy-%'
            AND NOT receipt.completes
            AND NEW.plan->'repeatable' = 'true'::jsonb
            AND NEW.plan->'take' = '[]'::jsonb
            AND NEW.plan #>> '{give,count}' = '1'
            AND NEW.plan #> '{give,contents}' = '[]'::jsonb
            AND coalesce(NEW.plan->'outfit','null'::jsonb) = 'null'::jsonb
            AND coalesce(NEW.plan->'outfits','[]'::jsonb) = '[]'::jsonb
            AND coalesce(NEW.plan->'achievement','null'::jsonb) = 'null'::jsonb
            AND coalesce(NEW.plan->'participants','[]'::jsonb) = '[]'::jsonb
            AND (
                NEW.plan->'inventory' = jsonb_build_array(jsonb_build_object(
                    'item',NEW.plan #>> '{give,item}','minimum',0,'maximum',0))
                OR (
                    -- Stage 56 sells supplies even when another is already held.
                    NOT (NEW.plan ? 'inventory')
                    AND receipt.track_keys = ARRAY['oteryn:quest-progress/quest/u7_6/explorer_society/the_astral_portals']
                    AND receipt.values_before = ARRAY[56]::bigint[]
                    AND NEW.plan->>'npc' IN ('oteryn:npc.angus','oteryn:npc.mortimer')
                    AND EXISTS (
                        SELECT 1 FROM (VALUES
                            ('buy-crown-backpack-56','oteryn:item.tibia.i9605','800'),
                            ('buy-orichalcum-pearl-56','oteryn:item.tibia.i5021','80')
                        ) sale(suffix,item,price)
                        WHERE NEW.transition_key = 'oteryn:quest-reward/explorer-society/'
                            || split_part(NEW.plan->>'npc','.',2) || '/' || sale.suffix
                          AND NEW.plan #>> '{give,item}' = sale.item
                          AND NEW.plan #>> '{fee,gold}' = sale.price
                          AND NEW.plan #> '{fee,include_bank}' = 'true'::jsonb
                    )
                )
            )
            AND cardinality(receipt.track_keys) = 1
            AND NEW.plan #> '{storage,0,preserve}' = 'true'::jsonb
            AND receipt.values_before = receipt.values_after
            AND game_quest_reward_effects_valid(NEW.plan,receipt.track_keys,receipt.values_before,receipt.values_after)
            AND EXISTS (
                SELECT 1 FROM game_quest_reward_fees f
                 WHERE f.character_id = NEW.character_id AND f.cause_id = NEW.cause_id
                   AND f.cause_ordinal = NEW.cause_ordinal AND f.transition_key = NEW.transition_key
                   AND f.committed_character_revision = receipt.committed_character_revision
                   AND f.created_xact_id = pg_current_xact_id()
                   AND f.fee_gold_units::text = NEW.plan #>> '{fee,gold}'
                   AND f.include_bank::text = NEW.plan #>> '{fee,include_bank}'
            )
        ),false))$proof$);
END $migration$;
