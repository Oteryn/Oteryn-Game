-- The Weekly Task Expansion is granted by the Task Board writer of the buyer's
-- session, together with its delivery row. The service decision follows in its own
-- transaction, so its proof accepts that earlier delivery row. Every other service
-- still commits with the delivery row of the same transaction.
CREATE OR REPLACE FUNCTION game_store_service_decision_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE
    published BOOLEAN;
    delivered BOOLEAN;
    effect BOOLEAN;
BEGIN
    SELECT EXISTS (
        SELECT 1 FROM public.game_store_service_receipts r
        WHERE r.operation_id=NEW.operation_id AND r.recovery_generation=NEW.recovery_generation
    ) INTO published;
    IF NEW.created_xact_id IS DISTINCT FROM pg_current_xact_id() OR published = NEW.local_only THEN
        RAISE EXCEPTION 'Store service decision requires its atomic receipt' USING ERRCODE='23514';
    END IF;

    IF NEW.operation_kind = 'REVOKE_UNCLAIMED' THEN
        -- A conflict does not prove that nothing was applied, so it is not refunded.
        IF NOT NEW.local_only AND NOT EXISTS (
            SELECT 1 FROM public.game_store_service_decisions d
            WHERE d.operation_id=NEW.delivery_operation_id AND d.operation_kind='DELIVER'
              AND (d.local_only OR (d.account_id=NEW.account_id AND d.entitlement_id=NEW.entitlement_id))
              AND NEW.result_code=CASE d.result_code
                  WHEN 'STORE_OK' THEN 'STORE_LINE_ALREADY_CLAIMED'
                  WHEN 'STORE_OPERATION_CONFLICT' THEN 'STORE_OPERATION_CONFLICT'
                  ELSE 'STORE_OK' END
        ) THEN
            RAISE EXCEPTION 'Store service refund must match its delivery decision' USING ERRCODE='23514';
        END IF;
        RETURN NULL;
    END IF;

    SELECT count(*) > 0, coalesce(bool_or(
        (d.xmin=pg_current_xact_id()::xid AND d.recovery_generation=NEW.recovery_generation
            OR d.recovery_generation<=NEW.recovery_generation AND EXISTS (
                SELECT 1 FROM public.game_store_service_purchases s
                WHERE s.operation_id=d.operation_id AND s.purchase_id=NEW.purchase_request_id
                  AND s.kind='WEEKLY_TASK_EXPANSION'))
        AND d.item_instance_id IS NULL
        AND d.account_id=NEW.account_id AND d.character_id=NEW.character_id AND d.world_id=NEW.world_id
        AND d.fulfilment_unit_id=NEW.entitlement_id::text
        AND EXISTS (SELECT 1 FROM public.store_purchase_requests p
            WHERE p.purchase_request_id=NEW.purchase_request_id AND p.state=2
              AND game_store_accepted_operation(p.answer)=NEW.operation_id)
    ), false)
    INTO delivered, effect
    FROM public.store_delivery_receipts d WHERE d.operation_id=NEW.operation_id;
    IF (NEW.outcome='COMMITTED' AND NOT effect)
        OR (NEW.outcome='REJECTED' AND delivered AND NEW.result_code<>'STORE_OPERATION_CONFLICT') THEN
        RAISE EXCEPTION 'Store service decision requires its atomic effect or none' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
