-- A stored service refusal ends the reservation of its purchase. Every arm for a
-- purchase refusal or a restore conflict is kept as it was. A reported operation
-- conflict does not prove that nothing was applied, so it releases nothing.
CREATE FUNCTION game_store_service_refused(operation UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,public AS $$
    SELECT EXISTS (
        SELECT 1 FROM public.game_store_service_decisions d
        WHERE d.operation_id=$1 AND d.operation_kind='DELIVER' AND d.outcome='REJECTED'
          AND d.result_code<>'STORE_OPERATION_CONFLICT'
    );
$$;
REVOKE ALL ON FUNCTION game_store_service_refused(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_service_refused(UUID) TO oteryn_game_runtime, oteryn_game_control;

CREATE OR REPLACE FUNCTION game_prey_purchase_release_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    retained BYTEA;
    answer JSONB;
BEGIN
    SELECT r.answer INTO retained FROM store_purchase_requests r
    WHERE r.purchase_request_id=OLD.purchase_id AND r.character_id=OLD.character_id AND r.state=2;
    IF EXISTS (
        SELECT 1 FROM game_store_restore_conflicts conflict
        WHERE conflict.operation_id=game_store_accepted_operation(retained)
    ) OR game_store_service_refused(game_store_accepted_operation(retained)) THEN
        RETURN OLD;
    END IF;
    answer := convert_from(retained,'UTF8')::jsonb;
    IF answer IS NULL
       OR answer->'order_id' IS DISTINCT FROM 'null'::jsonb
       OR answer->'operation_ids' IS DISTINCT FROM '[]'::jsonb
       OR COALESCE(answer->>'result','') NOT IN (
           'STALE_QUOTE','OFFER_UNAVAILABLE','PURCHASE_DISABLED','INSUFFICIENT_BALANCE','ACCOUNT_RESTRICTED'
       ) THEN
        RAISE EXCEPTION 'Prey purchase reservation requires a definitive Store refusal or restore conflict'
            USING ERRCODE='23514';
    END IF;
    RETURN OLD;
END $$;

CREATE OR REPLACE FUNCTION game_store_service_purchase_transition() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF OLD.operation_id IS NOT NULL THEN
        RAISE EXCEPTION 'committed Store service is immutable' USING ERRCODE='23514';
    END IF;
    IF TG_OP='DELETE' THEN
        IF NOT EXISTS (SELECT 1 FROM public.store_purchase_requests r
            WHERE r.purchase_request_id=OLD.purchase_id AND r.state=2
              AND (public.game_store_service_refused(public.game_store_accepted_operation(r.answer))
                OR (convert_from(r.answer,'UTF8')::jsonb->>'result' IN (
                      'STALE_QUOTE','OFFER_UNAVAILABLE','PURCHASE_DISABLED','INSUFFICIENT_BALANCE','ACCOUNT_RESTRICTED')
                  AND convert_from(r.answer,'UTF8')::jsonb->'operation_ids'='[]'::jsonb
                  AND convert_from(r.answer,'UTF8')::jsonb->'order_id'='null'::jsonb))) THEN
            RAISE EXCEPTION 'Store service release requires terminal refusal' USING ERRCODE='23514';
        END IF;
        RETURN OLD;
    END IF;
    IF NEW.operation_id IS NULL OR (to_jsonb(NEW)-'operation_id') IS DISTINCT FROM (to_jsonb(OLD)-'operation_id') THEN
        RAISE EXCEPTION 'Store service reservation facts are immutable' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION game_store_character_service_reservation_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF OLD.state=1 AND NEW.state=2 AND EXISTS (
        SELECT 1 FROM store_delivery_receipts r WHERE r.purchase_request_id=NEW.purchase_request_id
            AND r.entitlement_key='store-character-service'
    ) THEN RETURN NULL; END IF;
    IF OLD.state=1 AND NEW.state=3 AND EXISTS (
        SELECT 1 FROM store_purchase_requests p WHERE p.purchase_request_id=NEW.purchase_request_id
            AND p.state=2 AND (
                convert_from(p.answer,'UTF8')::jsonb->>'result' IN (
                    'STALE_QUOTE','OFFER_UNAVAILABLE','PURCHASE_DISABLED','INSUFFICIENT_BALANCE','ACCOUNT_RESTRICTED'
                ) OR EXISTS (
                    SELECT 1 FROM game_store_restore_conflicts r
                    WHERE r.operation_id=game_store_accepted_operation(p.answer)
                      AND r.delivery_operation_id IS NULL
                ) OR game_store_service_refused(game_store_accepted_operation(p.answer))
            )
    ) THEN RETURN NULL; END IF;
    RAISE EXCEPTION 'Character Store reservation requires a terminal decision' USING ERRCODE='23514';
END $$;

-- The body of 3300 with the arm of 3562, plus the service refusal. The answer
-- trigger of 3300 calls it too, so an answer that arrives after the refusal
-- still releases its reservation.
CREATE OR REPLACE FUNCTION game_store_release_restored_reservation(operation UUID) RETURNS void
LANGUAGE plpgsql STRICT SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    purchases UUID[];
    refused BOOLEAN;
BEGIN
    -- Serialize the two arrival orders. After waiting, the reads below see whichever
    -- side committed first, even when the outer statement began before that commit.
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:store-restore-operation:'||operation::text,0));
    refused := game_store_service_refused(operation);
    IF NOT (refused OR EXISTS (
        SELECT 1 FROM game_store_restore_conflicts
        WHERE operation_id=operation AND delivery_operation_id IS NULL
    )) OR EXISTS (SELECT 1 FROM store_delivery_receipts WHERE operation_id=operation) THEN
        RETURN;
    END IF;
    SELECT array_agg(purchase_request_id) INTO purchases FROM (
        SELECT purchase_request_id FROM store_purchase_requests
        WHERE state=2 AND game_store_accepted_operation(answer)=operation
        LIMIT 2
    ) matches;
    IF cardinality(purchases) IS DISTINCT FROM 1 THEN
        RETURN;
    END IF;

    UPDATE game_store_character_service_reservations SET state=3
        WHERE purchase_request_id=purchases[1] AND state=1;
    DELETE FROM game_character_store_cosmetics WHERE purchase_id=purchases[1] AND operation_id IS NULL;
    DELETE FROM game_prey_expansion_purchases WHERE purchase_id=purchases[1];
    DELETE FROM game_charm_expansion_purchases WHERE purchase_id=purchases[1];
    UPDATE game_hireling_store_reservations SET state=3 WHERE purchase_request_id=purchases[1] AND state=1;
    IF refused THEN
        DELETE FROM game_store_service_purchases WHERE purchase_id=purchases[1] AND operation_id IS NULL;
    END IF;
END $$;

CREATE FUNCTION game_store_service_release_refused() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    PERFORM public.game_store_release_restored_reservation(NEW.operation_id);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_service_release_refused() FROM PUBLIC;
CREATE TRIGGER store_service_refusal_release AFTER INSERT ON game_store_service_decisions
    FOR EACH ROW WHEN (NEW.operation_kind='DELIVER' AND NEW.outcome='REJECTED'
        AND NEW.result_code<>'STORE_OPERATION_CONFLICT')
    EXECUTE FUNCTION game_store_service_release_refused();
