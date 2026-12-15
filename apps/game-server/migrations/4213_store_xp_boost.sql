ALTER TABLE store_delivery_receipts DROP CONSTRAINT store_delivery_payload_kind;
ALTER TABLE store_delivery_receipts ADD CONSTRAINT store_delivery_payload_kind CHECK (
    (item_instance_id IS NOT NULL AND entitlement_key IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'prey-list-expansion' AND purchase_request_id IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key IN ('charm-expansion', 'permanent-prey-slot') AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key IS NULL AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-cosmetic:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-blessing:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key = ANY (ARRAY['store-character-service','store-xp-boost']) AND purchase_request_id IS NOT NULL)
);

DROP TRIGGER store_hireling_delivery_proven ON store_delivery_receipts;
CREATE CONSTRAINT TRIGGER store_hireling_delivery_proven
    AFTER INSERT ON store_delivery_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (
        NEW.purchase_request_id IS NOT NULL
        AND NEW.entitlement_key IS DISTINCT FROM 'charm-expansion'
        AND NEW.entitlement_key IS DISTINCT FROM 'permanent-prey-slot'
        AND NEW.entitlement_key IS DISTINCT FROM 'store-character-service'
        AND NEW.entitlement_key IS DISTINCT FROM 'store-xp-boost'
        AND (NEW.entitlement_key IS NULL OR (
            NEW.entitlement_key NOT LIKE 'store-cosmetic:%'
            AND NEW.entitlement_key NOT LIKE 'store-blessing:%'
        ))
    ) EXECUTE FUNCTION game_store_hireling_delivery_proven();

-- One outstanding debit per character. A successful reservation stays as
-- evidence of the tier paid in the server-save period that quoted it.
CREATE TABLE game_store_xp_checkouts (
    purchase_id UUID PRIMARY KEY REFERENCES store_purchase_requests(purchase_request_id),
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    world_id UUID NOT NULL,
    reset_epoch NUMERIC NOT NULL,
    tier SMALLINT NOT NULL CHECK (tier BETWEEN 1 AND 5),
    operation_id UUID UNIQUE REFERENCES game_character_store_xp_boosts(operation_id),
    UNIQUE (character_id, world_id, reset_epoch, tier)
);
CREATE UNIQUE INDEX game_store_xp_one_pending ON game_store_xp_checkouts(character_id)
    WHERE operation_id IS NULL;
GRANT SELECT, INSERT, DELETE ON game_store_xp_checkouts TO oteryn_game_runtime;

CREATE FUNCTION game_store_xp_boost_tier(p_character UUID, p_world UUID)
RETURNS TABLE (epoch NUMERIC, tier SMALLINT)
LANGUAGE sql VOLATILE SET search_path = pg_catalog, public, pg_temp AS $$
    WITH instant AS MATERIALIZED (SELECT game_daily_effect_now() AS at)
    SELECT reset.reset_epoch, (1 + coalesce((
        SELECT max(c.tier) FROM game_store_xp_checkouts c
        WHERE c.character_id = p_character AND c.world_id = p_world AND c.reset_epoch = reset.reset_epoch
    ), 0))::smallint
    FROM (SELECT reset_epoch FROM game_world_reset_history
        WHERE world_id = p_world ORDER BY reset_epoch DESC LIMIT 1) reset
    WHERE NOT EXISTS (SELECT 1 FROM game_store_xp_checkouts
        WHERE character_id = p_character AND operation_id IS NULL)
      AND NOT EXISTS (SELECT 1 FROM game_character_store_xp_boosts, instant
        WHERE character_id = p_character AND world_id = p_world
          AND starts_at <= instant.at AND expires_at > instant.at);
$$;
REVOKE ALL ON FUNCTION game_store_xp_boost_tier(UUID, UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_xp_boost_tier(UUID, UUID) TO oteryn_game_runtime;

CREATE FUNCTION game_store_deliver_xp_boost() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    started TIMESTAMPTZ := game_daily_effect_now();
BEGIN
    INSERT INTO game_character_store_xp_boosts
        (operation_id, character_id, world_id, starts_at, expires_at, percent)
    VALUES (NEW.operation_id, NEW.character_id, NEW.world_id, started, started + interval '1 hour', 50);
    UPDATE game_store_xp_checkouts c SET operation_id = NEW.operation_id
    FROM game_store_purchase_history h JOIN store_purchase_requests p USING (purchase_request_id)
    WHERE c.purchase_id = NEW.purchase_request_id AND c.operation_id IS NULL
      AND c.character_id = NEW.character_id AND c.world_id = NEW.world_id
      AND h.purchase_request_id = c.purchase_id AND h.account_id = NEW.account_id
      AND h.character_id = NEW.character_id AND h.offer_key = 'store:xp-boost:' || c.tier
      AND p.state = 2 AND convert_from(p.answer,'UTF8')::jsonb->'operation_ids' = jsonb_build_array(NEW.operation_id);
    IF NOT FOUND THEN
        RAISE EXCEPTION 'XP boost requires the reserved paid tier and operation' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION game_store_deliver_xp_boost() FROM PUBLIC;
CREATE TRIGGER store_deliver_xp_boost AFTER INSERT ON store_delivery_receipts
    FOR EACH ROW WHEN (NEW.entitlement_key = 'store-xp-boost')
    EXECUTE FUNCTION game_store_deliver_xp_boost();
