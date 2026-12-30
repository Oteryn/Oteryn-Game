-- Validate the original child independently of its current carried slot.
-- The carried guard separately locks the instance and proves custody.
CREATE FUNCTION game_quest_nested_text_matches(p_actor UUID, p_item UUID, p_source TEXT)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT EXISTS (
   SELECT 1 FROM game_reward_claims c
   JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
     AND r.character_id=c.character_id AND r.claim_production_key=c.claim_production_key
     AND r.claim_family=c.claim_family
   CROSS JOIN LATERAL jsonb_array_elements(r.contents_plan) child
   JOIN game_item_instances i ON i.item_instance_id=(child->>'item_instance_id')::uuid
     AND i.minted_transaction_id=(child->>'transaction_id')::uuid
   JOIN game_item_texts t ON t.item_instance_id=i.item_instance_id
   WHERE c.character_id=p_actor AND c.claim_family='RewardClaim' AND c.claim_production_key=p_source
     AND i.item_instance_id=p_item AND i.lifecycle=1 AND i.quantity=1
     AND i.definition_family='Item' AND i.definition_production_key=child->>'production_key'
     AND child->>'quantity'='1' AND t.text=child->>'text'
     AND t.writer_character_id IS NULL AND t.text_revision=1
 )
$$;

DO $migration$
DECLARE
 body TEXT := pg_get_functiondef('game_quest_callback_admit()'::regprocedure);
 original CONSTANT TEXT := 'game_quest_callback_accepts_authored_text(NEW.transition_key,i.item_instance_id)';
 replacement CONSTANT TEXT := $guard$(game_quest_callback_accepts_authored_text(NEW.transition_key,i.item_instance_id)
                       OR CASE WHEN NEW.transition_key LIKE 'oteryn:quest-npc/%' THEN
                         coalesce(convert_from(NEW.proof,'UTF8')::jsonb->'selected_rules' ? NEW.transition_key,false)
                         AND game_quest_nested_text_matches(NEW.character_id,i.item_instance_id,
                             convert_from(NEW.proof,'UTF8')::jsonb->>'authored_source')
                       ELSE false END)$guard$;
BEGIN
 IF (length(body)-length(replace(body,original,'')))/length(original) <> 1 THEN
  RAISE EXCEPTION 'unexpected written quest input guard';
 END IF;
 EXECUTE replace(body,original,replacement);
 EXECUTE format('ALTER FUNCTION game_quest_nested_text_matches(UUID,UUID,TEXT) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

REVOKE ALL ON FUNCTION game_quest_nested_text_matches(UUID,UUID,TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_nested_text_matches(UUID,UUID,TEXT) TO oteryn_game_runtime;
