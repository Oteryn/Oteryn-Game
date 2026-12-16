-- Add journal-backed Prey packs while retaining existing Store profile receipts.
DO $migration$
DECLARE shape text;
BEGIN
    SELECT conname INTO STRICT shape FROM pg_constraint
    WHERE conrelid='game_store_service_purchases'::regclass
      AND contype='c' AND pg_get_constraintdef(oid) LIKE '%XP_BOOST%';
    EXECUTE format('ALTER TABLE game_store_service_purchases DROP CONSTRAINT %I',shape);
END $migration$;
ALTER TABLE game_store_service_purchases
    ADD CONSTRAINT game_store_service_purchase_effect CHECK ((kind='PREY_WILDCARDS' AND amount IN (5,20) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='XP_BOOST' AND amount BETWEEN 1 AND 5 AND reset_epoch IS NOT NULL AND cardinality(blessing_keys)=0)
        OR (kind='BLESSINGS' AND amount IN (1,5) AND reset_epoch IS NULL
            AND cardinality(blessing_keys) IN (1,8) AND array_position(blessing_keys,NULL) IS NULL)
        OR (kind IN ('WEEKLY_TASK_EXPANSION','INSTANT_REWARD_ACCESS') AND amount=1 AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='PREMIUM_TIME' AND amount IN (30,90,180,360) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0));
CREATE UNIQUE INDEX game_store_prey_purchase_pending
    ON game_store_service_purchases(account_id,world_id)
    WHERE operation_id IS NULL AND kind='PREY_WILDCARDS';

CREATE FUNCTION game_store_prey_credit_limit(account uuid, world uuid) RETURNS smallint
LANGUAGE sql STABLE SET search_path=pg_catalog,public AS $$
    SELECT coalesce((SELECT 50-amount FROM public.game_store_service_purchases
        WHERE account_id=$1 AND world_id=$2 AND kind='PREY_WILDCARDS'
          AND operation_id IS NULL),52)::smallint;
$$;
REVOKE ALL ON FUNCTION game_store_prey_credit_limit(uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_prey_credit_limit(uuid,uuid) TO oteryn_game_runtime;

ALTER TABLE game_account_prey_wildcard_entries DROP CONSTRAINT prey_wildcard_entry_values;
ALTER TABLE game_account_prey_wildcard_entries ADD CONSTRAINT prey_wildcard_entry_values CHECK (
    balance_before BETWEEN 0 AND 52 AND balance_after BETWEEN 0 AND 52
    AND (previous_claim_id IS NOT NULL OR balance_before=0)
    AND (
        (kind='DAILY_REWARD' AND requested IN (1,2,3,4)
            AND credited BETWEEN 0 AND requested AND balance_after=balance_before+credited)
        OR (kind='SPEND' AND requested BETWEEN 1 AND 15 AND credited=0 AND balance_after=balance_before-requested)
        OR (kind='STORE' AND requested IN (1,5,20) AND credited=requested AND balance_after=balance_before+credited)
    )
);

CREATE FUNCTION game_store_prey_capacity_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE capacity smallint := public.game_store_prey_credit_limit(NEW.account_id,NEW.world_id);
BEGIN
    IF (NEW.kind='DAILY_REWARD' AND NEW.credited<>least(NEW.requested,greatest(0,capacity-NEW.balance_before)))
        OR (NEW.kind='STORE' AND NEW.balance_after>capacity) THEN
        RAISE EXCEPTION 'Prey credit must account for reserved Store capacity' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_store_prey_capacity_guard() FROM PUBLIC;
CREATE TRIGGER game_store_prey_capacity_guard BEFORE INSERT ON game_account_prey_wildcard_entries
    FOR EACH ROW EXECUTE FUNCTION game_store_prey_capacity_guard();

CREATE OR REPLACE FUNCTION game_store_prey_wildcard_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.game_store_prey_operations o
        WHERE o.operation_id=NEW.claim_id AND o.account_id=NEW.account_id AND o.world_id=NEW.world_id
            AND o.result_code='STORE_OK' AND o.quantity=NEW.credited
            AND ((o.offer_key='store:prey-wildcard' AND o.quantity=1)
                OR (o.offer_key='store:prey-wildcard-pack-5' AND o.quantity=5))
            AND o.created_xact_id=pg_current_xact_id()
    ) AND NOT EXISTS (
        SELECT 1 FROM public.game_store_service_purchases p
        JOIN public.store_delivery_receipts d USING (operation_id)
        JOIN public.store_purchase_requests r ON r.purchase_request_id=p.purchase_id
        WHERE p.operation_id=NEW.claim_id AND p.account_id=NEW.account_id
          AND p.world_id=NEW.world_id AND p.kind='PREY_WILDCARDS' AND p.amount=NEW.requested
          AND d.account_id=p.account_id AND d.world_id=p.world_id
          AND d.character_id=p.character_id AND r.character_id=p.character_id
          AND r.account_id=p.account_id AND r.state=2
          AND NEW.balance_after<=50 AND d.xmin=pg_current_xact_id()::xid
    ) THEN
        RAISE EXCEPTION 'Store wildcard requires its atomic delivery decision' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;

CREATE OR REPLACE FUNCTION game_store_service_settlement_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.store_delivery_receipts d
        JOIN public.store_receipt_outbox o USING(operation_id)
        JOIN public.store_purchase_requests p ON p.purchase_request_id=NEW.purchase_id
        WHERE d.operation_id=NEW.operation_id AND d.xmin=pg_current_xact_id()::xid
          AND d.item_instance_id IS NULL AND d.entitlement_key='store-service' AND d.account_id=NEW.account_id
          AND d.world_id=NEW.world_id AND d.character_id=NEW.character_id
          AND p.account_id=d.account_id AND p.character_id=d.character_id AND p.state=2
          AND convert_from(p.answer,'UTF8')::jsonb->>'result'='ACCEPTED'
          AND convert_from(p.answer,'UTF8')::jsonb->'operation_ids'=jsonb_build_array(d.operation_id::text)
    ) OR (NEW.kind='XP_BOOST' AND NOT EXISTS (
        SELECT 1 FROM public.game_store_hunting_xp_boosts b
        WHERE b.operation_id=NEW.operation_id AND b.character_id=NEW.character_id
          AND b.world_id=NEW.world_id AND b.remaining_minutes=60 AND b.xmin=pg_current_xact_id()::xid
    )) OR (NEW.kind='PREY_WILDCARDS' AND NOT EXISTS (
        SELECT 1 FROM public.game_account_prey_wildcard_entries e
        WHERE e.claim_id=NEW.operation_id AND e.account_id=NEW.account_id AND e.world_id=NEW.world_id
          AND e.kind='STORE' AND e.credited=NEW.amount AND e.xmin=pg_current_xact_id()::xid
    )) OR (NEW.kind='WEEKLY_TASK_EXPANSION' AND NOT EXISTS (
        SELECT 1 FROM public.game_task_board_expansion_deliveries d
        WHERE d.delivery_reference='store-service:'||NEW.operation_id::text
          AND d.character_id=NEW.character_id AND d.world_id=NEW.world_id
          AND d.created_xact_id=pg_current_xact_id()
    )) OR (NEW.kind='BLESSINGS' AND EXISTS (
        SELECT 1 FROM unnest(NEW.blessing_keys) k(key) WHERE NOT EXISTS (
            SELECT 1 FROM public.game_character_blessings b
            LEFT JOIN public.game_character_blessing_extra_charges e USING(character_id,blessing_key)
            WHERE b.character_id=NEW.character_id AND b.blessing_key=k.key
              AND ((NEW.amount=1 AND b.provenance=NEW.operation_id::text AND b.xmin=pg_current_xact_id()::xid)
                 OR (e.grant_operation_id=NEW.operation_id AND e.xmin=pg_current_xact_id()::xid))
        )
    )) THEN
        RAISE EXCEPTION 'Store service receipt requires its atomic benefit and outbox' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_service_settlement_guard() FROM PUBLIC;
