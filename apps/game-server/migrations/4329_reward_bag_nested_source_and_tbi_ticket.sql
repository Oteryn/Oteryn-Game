-- The generated Red Christmas Bundle recipe already admits seven outputs.
-- Its nested source uses the existing exact-row custody, retirement and debit triggers.
DO $migration$
DECLARE previous TEXT;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT previous
    FROM pg_constraint
    WHERE conrelid = 'game_item_craft_records'::regclass
      AND conname = 'game_item_craft_event_source_location_check';

    ALTER TABLE game_item_craft_records
        DROP CONSTRAINT game_item_craft_event_source_location_check;
    EXECUTE format($constraint$
        ALTER TABLE game_item_craft_records
            ADD CONSTRAINT game_item_craft_event_source_location_check
            CHECK ((%s) OR (
                recipe = 'oteryn:reward-bag.event_6506'
                AND consume_source
                AND ingredient_item_instance_id IS NULL
                AND before_item->>'definition_production_key'
                    IS NOT DISTINCT FROM 'oteryn:item.tibia.i6506'
                AND jsonb_array_length(outputs) = 7
                AND jsonb_typeof(event_source_location) IS NOT DISTINCT FROM 'object'
                AND octet_length(event_source_location::text) BETWEEN 2 AND 4096
                AND event_source_location ?& ARRAY['item_instance_id', 'parent_item_instance_id',
                    'world_id', 'placement_ordinal', 'placed_transaction_id']
            ))
    $constraint$, previous);
END $migration$;

-- Chester takes the original Green Claw diary. As with Rabaz's book (3077), the
-- receipt must belong to this exact instance and its minted text must be intact.
CREATE OR REPLACE FUNCTION game_quest_callback_accepts_authored_text(p_transition TEXT, p_item UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT EXISTS (
   SELECT 1 FROM game_item_instances i
   JOIN game_item_texts t USING (item_instance_id)
   JOIN game_reward_claim_mint_receipts r USING (item_instance_id)
   WHERE i.item_instance_id = $2 AND i.lifecycle = 1 AND i.quantity = 1
     AND i.definition_family = 'Item' AND r.claim_family = 'RewardClaim'
     AND t.writer_character_id IS NULL AND t.text_revision = 1 AND t.text = r.root_text
     AND ($1, i.definition_production_key, r.claim_production_key) IN (
       ('oteryn:quest-reward/an-interest-in-botany/s4',
        'oteryn:item.tibia.i11699',
        'oteryn:reward-claim.quest.u8_6.an_interest_in_botany.botany_almanach'),
       ('oteryn:quest-reward/secret-service-tbi-green-claw-report',
        'oteryn:item.tibia.i5956',
        'oteryn:reward-claim.quest.u8_1.secret_service.lottery_ticket')
     )
 )
$$;

DO $migration$
BEGIN
 EXECUTE format('ALTER FUNCTION game_quest_callback_accepts_authored_text(TEXT,UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
