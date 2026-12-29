-- Amber takes back her notebook from the Short Sword quest. As with the ticket and the
-- almanach, the receipt must belong to this exact instance and its text must be intact.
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
        'oteryn:reward-claim.quest.u8_1.secret_service.lottery_ticket'),
       ('oteryn:quest-reward/classic-amber-notebook',
        'oteryn:item.tibia.i2821',
        'oteryn:reward-claim.kv.shortswordbook')
     )
 )
$$;

DO $migration$
BEGIN
 EXECUTE format('ALTER FUNCTION game_quest_callback_accepts_authored_text(TEXT,UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

REVOKE ALL ON FUNCTION game_quest_callback_accepts_authored_text(TEXT,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_callback_accepts_authored_text(TEXT,UUID) TO oteryn_game_runtime;
