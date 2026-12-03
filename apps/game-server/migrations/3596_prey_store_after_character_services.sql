-- 3562 rebuilt the Store receipt shape for Character services from a base
-- without the Permanent Prey Slot (3552). Restore the union: the slot keeps its
-- own proof (store_permanent_prey_slot_proven) and needs no hireling proof.
ALTER TABLE store_delivery_receipts DROP CONSTRAINT store_delivery_payload_kind;
ALTER TABLE store_delivery_receipts ADD CONSTRAINT store_delivery_payload_kind CHECK (
    (item_instance_id IS NOT NULL AND entitlement_key IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'prey-list-expansion' AND purchase_request_id IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key IN ('charm-expansion', 'permanent-prey-slot') AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key IS NULL AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-cosmetic:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-blessing:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'store-character-service' AND purchase_request_id IS NOT NULL)
);

DROP TRIGGER store_hireling_delivery_proven ON store_delivery_receipts;
CREATE CONSTRAINT TRIGGER store_hireling_delivery_proven
    AFTER INSERT ON store_delivery_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (
        NEW.purchase_request_id IS NOT NULL
        AND NEW.entitlement_key IS DISTINCT FROM 'charm-expansion'
        AND NEW.entitlement_key IS DISTINCT FROM 'permanent-prey-slot'
        AND NEW.entitlement_key IS DISTINCT FROM 'store-character-service'
        AND (NEW.entitlement_key IS NULL OR (
            NEW.entitlement_key NOT LIKE 'store-cosmetic:%'
            AND NEW.entitlement_key NOT LIKE 'store-blessing:%'
        ))
    ) EXECUTE FUNCTION game_store_hireling_delivery_proven();

-- A pending Prey Store debit is retried in the World it was reserved in. A
-- World transfer must not move an unresolved reservation of either product,
-- and never moves a Permanent Prey Slot reservation (account and World keyed).
CREATE OR REPLACE FUNCTION game_character_world_transfer_dispose() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT game_character_world_transfer_rekeys(OLD.character_id,OLD.world_id,NEW.world_id) THEN
        RAISE EXCEPTION 'World dispositions require a fenced transfer' USING ERRCODE='23514';
    END IF;
    IF EXISTS (
        SELECT 1 FROM game_prey_expansion_purchases p
        WHERE p.character_id=OLD.character_id
          AND CASE WHEN p.slot_account_id IS NULL THEN NOT EXISTS (
                  SELECT 1 FROM game_character_prey_expansions e WHERE e.character_id=p.character_id)
              ELSE NOT EXISTS (
                  SELECT 1 FROM store_delivery_receipts r
                  WHERE r.purchase_request_id=p.purchase_id AND r.character_id=p.character_id
                    AND r.entitlement_key='permanent-prey-slot')
              END
    ) THEN
        RAISE EXCEPTION 'World transfer requires every Prey Store purchase resolved' USING ERRCODE='23514';
    END IF;

    -- Cells and house origins are only meaningful in their source World.
    DELETE FROM game_character_last_positions WHERE character_id=OLD.character_id;
    -- Timers, skulls and forfeiture follow the Character. Live opponent edges
    -- expire on leaving their World; immutable PvP receipts retain the history.
    UPDATE game_character_pvp_state SET world_id=NEW.world_id,revision=revision+1
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id;
    DELETE FROM game_character_pvp_ledger
        WHERE victim_character_id=OLD.character_id OR contributor_character_id=OLD.character_id;
    DELETE FROM game_character_pvp_aggression WHERE attacker=OLD.character_id OR target=OLD.character_id;
    UPDATE game_character_task_boards SET world_id=NEW.world_id
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id;

    -- The entitlement and fulfilled reservation follow the Character. Store
    -- delivery receipts and daily claim receipts preserve the original World.
    UPDATE game_character_prey_expansions SET world_id=NEW.world_id
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id;
    -- A Permanent Prey Slot belongs to the account in its purchase World: its
    -- reservation stays there with the account unlock it proves.
    UPDATE game_prey_expansion_purchases SET world_id=NEW.world_id
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id AND slot_account_id IS NULL;
    UPDATE game_charm_expansion_purchases SET world_id=NEW.world_id
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id;
    -- Charm entitlement itself has only a Character key.

    -- Move each ledger with its head in one statement so the composite foreign
    -- keys still cover the chain. Cosmetic grants are read by Character.
    WITH credit_entries AS (
        UPDATE game_character_cosmetic_token_entries SET world_id=NEW.world_id
            WHERE character_id=OLD.character_id AND world_id=OLD.world_id
    ), spend_entries AS (
        UPDATE game_cosmetic_token_purchases SET world_id=NEW.world_id
            WHERE character_id=OLD.character_id AND world_id=OLD.world_id
    ), credit_head AS (
        UPDATE game_character_cosmetic_tokens SET world_id=NEW.world_id
            WHERE character_id=OLD.character_id AND world_id=OLD.world_id
    )
    UPDATE game_character_cosmetic_token_spends SET world_id=NEW.world_id
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id;

    WITH entries AS (
        UPDATE game_character_bounty_reroll_token_entries SET world_id=NEW.world_id
            WHERE character_id=OLD.character_id AND world_id=OLD.world_id
    )
    UPDATE game_character_bounty_reroll_tokens SET world_id=NEW.world_id
        WHERE character_id=OLD.character_id AND world_id=OLD.world_id;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_character_world_transfer_dispose() FROM PUBLIC;
