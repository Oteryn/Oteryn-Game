-- Keep the original claim, item and outbox proofs. Only the location can differ.
ALTER TABLE game_reward_claim_mint_receipts
    ALTER COLUMN destination_parent_item_instance_id DROP NOT NULL,
    ALTER COLUMN destination_ordinal DROP NOT NULL,
    ADD COLUMN belt_revision_before NUMERIC(20,0),
    ADD CONSTRAINT game_reward_claim_one_destination CHECK (
        (belt_revision_before IS NULL AND destination_parent_item_instance_id IS NOT NULL
         AND destination_ordinal IS NOT NULL)
        OR (belt_revision_before IS NOT NULL AND belt_revision_before BETWEEN 1 AND 18446744073709551614
            AND destination_parent_item_instance_id IS NULL AND destination_ordinal IS NULL
            AND quantity=1 AND NOT backpack_outputs AND contents_capacity IS NULL
            AND additional_capacity IS NULL AND root_text IS NULL));

-- Slot 10 is the inert extra equipment slot. A matching quest USE, mint and
-- revision must all be visible in this transaction before any proof can pass.
CREATE FUNCTION game_quest_belt_mint_proven(p_transaction UUID,p_item UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_reward_claim_mint_receipts r
        JOIN game_quest_reward_sources q ON q.mint_transaction_id=r.transaction_id
        JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
        JOIN game_character_equipment_slots e ON e.item_instance_id=i.item_instance_id
        JOIN game_character_equipment_state s ON s.character_id=e.character_id
        WHERE r.transaction_id=p_transaction AND r.item_instance_id=p_item
          AND r.created_xact_id=pg_current_xact_id() AND q.created_xact_id=pg_current_xact_id()
          AND q.character_id=r.character_id AND q.cause_id=r.game_session_id
          AND q.cause_ordinal=r.command_id AND q.transition_key=r.claim_production_key
          AND q.plan #> '{world_callback,effects,belt_fallback}'='true'::jsonb
          AND q.plan #>> '{give,item}'=i.definition_production_key
          AND q.plan #>> '{give,count}'='1'
          AND i.minted_transaction_id=r.transaction_id AND i.lifecycle=1 AND i.quantity=1
          AND e.character_id=r.character_id AND e.world_id=i.world_id
          AND e.placed_transaction_id=r.transaction_id AND e.slot=10
          AND s.last_transaction_id=r.transaction_id AND s.revision=r.belt_revision_before+1
    )
$$;

DO $migration$
DECLARE
    body TEXT; name TEXT; arm TEXT; pos INTEGER;
    original TEXT := $old$OR item_places <> 1
       OR slot_item IS NULL
       OR NOT EXISTS (
           SELECT 1 FROM game_item_container_entries e
            WHERE e.item_instance_id = NEW.item_instance_id
              AND e.character_id = NEW.character_id
              AND e.parent_item_instance_id = NEW.destination_parent_item_instance_id
              AND e.parent_item_instance_id = slot_item
              AND e.placement_ordinal = NEW.destination_ordinal
              AND e.placed_transaction_id = NEW.transaction_id)$old$;
BEGIN
    EXECUTE format('ALTER FUNCTION game_quest_belt_mint_proven(UUID,UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
    body:=pg_get_functiondef('game_reward_claim_mint_consistency_guard()'::regprocedure);
    IF strpos(body,original)=0 THEN RAISE EXCEPTION 'claim destination proof missing'; END IF;
    EXECUTE replace(body,original,
        'OR (NEW.belt_revision_before IS NULL AND (FALSE '||original||'))
         OR (NEW.belt_revision_before IS NOT NULL AND (item_places <> 0
              OR NOT game_quest_belt_mint_proven(NEW.transaction_id,NEW.item_instance_id)))');

    FOREACH name IN ARRAY ARRAY['game_item_mint_consistency_guard',
        'game_equipment_slot_proven','game_equipment_state_proven'] LOOP
        body:=pg_get_functiondef((name||'()')::regprocedure);
        pos:=regexp_instr(body,E'\\mBEGIN\\M',1,1,1,'i');
        IF pos=0 THEN RAISE EXCEPTION 'guard entry missing %',name; END IF;
        IF name='game_item_mint_consistency_guard' THEN arm:=$arm$
            IF TG_OP='INSERT' AND game_quest_belt_mint_proven(NEW.minted_transaction_id,NEW.item_instance_id)
            THEN RETURN NULL; END IF;
        $arm$;
        ELSIF name='game_equipment_slot_proven' THEN arm:=$arm$
            IF TG_OP='INSERT' AND NEW.slot=10 AND game_quest_belt_mint_proven(NEW.placed_transaction_id,NEW.item_instance_id)
            THEN RETURN NULL; END IF;
        $arm$;
        ELSE arm:=$arm$
            IF NEW.combat_mode IS NOT DISTINCT FROM OLD.combat_mode AND NEW.revision=OLD.revision+1
              AND EXISTS(SELECT 1 FROM game_reward_claim_mint_receipts r
                WHERE r.transaction_id=NEW.last_transaction_id AND r.character_id=NEW.character_id
                  AND r.belt_revision_before=OLD.revision
                  AND game_quest_belt_mint_proven(r.transaction_id,r.item_instance_id))
            THEN RETURN NULL; END IF;
        $arm$;
        END IF;
        EXECUTE overlay(body placing arm from pos for 0);
    END LOOP;
END $migration$;
REVOKE ALL ON FUNCTION game_quest_belt_mint_proven(UUID,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_belt_mint_proven(UUID,UUID) TO oteryn_game_runtime;
