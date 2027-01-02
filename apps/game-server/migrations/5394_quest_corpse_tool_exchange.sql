-- Preserve the retained-tool proof from 3830 and 5236. An exchange can
-- instead prove the exact USE operand through the consumption receipt.
-- game_quest_reward_complete separately verifies the replacement MINT.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef(
        'game_quest_apply_corpse_decay(game_quest_corpse_samples,jsonb)'::regprocedure);
    anchor CONSTANT TEXT := $old$ IF NOT EXISTS(
  SELECT 1 FROM game_quest_callback_carried(sample.character_id,sample.world_id) carried$old$;
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'corpse decay tool guard changed';
    END IF;
    EXECUTE replace(body,anchor,$new$
 IF plan->'take' <> '[]'::jsonb THEN
  IF NOT EXISTS (
   SELECT 1 FROM game_quest_callback_consumptions c
   JOIN game_quest_reward_sources s USING(character_id,cause_id,cause_ordinal,transition_key)
   WHERE (c.character_id,c.cause_id,c.cause_ordinal,c.transition_key)
       = (sample.character_id,sample.cause_id,sample.cause_ordinal,sample.transition_key)
     AND c.created_xact_id=pg_current_xact_id() AND s.created_xact_id=c.created_xact_id
     AND s.plan=game_quest_apply_corpse_decay.plan AND s.mint_transaction_id IS NOT NULL
     AND jsonb_array_length(game_quest_apply_corpse_decay.plan->'take')=1
     AND game_quest_apply_corpse_decay.plan #>> '{take,0,item}'=game_quest_apply_corpse_decay.plan->>'carried_item' AND game_quest_apply_corpse_decay.plan #>> '{take,0,count}'='1'
     AND c.item_instance_id=sample.source_item AND c.quantity=1 AND c.replacement IS NULL
     AND c.before_item->>'world_id'=sample.world_id::TEXT
     AND c.before_item->>'definition_production_key'=game_quest_apply_corpse_decay.plan->>'carried_item'
     AND convert_from(c.proof,'UTF8')::jsonb->'reward_callback'=game_quest_apply_corpse_decay.plan
     AND convert_from(c.proof,'UTF8')::jsonb #> '{carried_use,intent}'=(
       SELECT jsonb_agg(get_byte(sample.ingress,n) ORDER BY n)
       FROM generate_series(0,octet_length(sample.ingress)-1) bytes(n))
  ) THEN
   RAISE EXCEPTION 'corpse decay lacks its exchanged tool' USING ERRCODE='23514';
  END IF;
 ELSIF NOT EXISTS(
  SELECT 1 FROM game_quest_callback_carried(sample.character_id,sample.world_id) carried$new$);
END
$migration$;
