-- A Platform grant names an item and a count, so two operations of one purchase can name
-- the same unit of its offer. This counts the units already delivered. The mint lines stay
-- unreadable for the runtime role.
CREATE FUNCTION game_store_unit_deliveries(
    purchase UUID, operation UUID, item TEXT, pieces BIGINT, furniture TEXT
) RETURNS BIGINT LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public AS $$
    SELECT count(*)
    FROM public.store_purchase_requests p
    CROSS JOIN LATERAL jsonb_array_elements_text(convert_from(p.answer,'UTF8')::jsonb->'operation_ids') AS accepted(id)
    JOIN public.store_delivery_receipts r ON r.operation_id=accepted.id::uuid
    JOIN public.game_reward_claim_inbox_mint_lines l ON l.item_instance_id=r.item_instance_id
    LEFT JOIN public.game_house_store_kits k ON k.item_instance_id=r.item_instance_id
    WHERE p.purchase_request_id=$1 AND p.state=2 AND r.operation_id<>$2
      AND l.definition_production_key=$3 AND l.quantity=$4 AND k.target_key IS NOT DISTINCT FROM $5;
$$;
REVOKE ALL ON FUNCTION game_store_unit_deliveries(UUID,UUID,TEXT,BIGINT,TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_unit_deliveries(UUID,UUID,TEXT,BIGINT,TEXT) TO oteryn_game_runtime;

-- The answer to a Platform request to take back an item that Game may not have delivered.
-- revoked_quantity is NULL when the item was already delivered and stays with the buyer.
CREATE TABLE game_store_item_revocations (
    operation_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(operation_id)),
    delivery_operation_id UUID NOT NULL UNIQUE CHECK (game_character_is_uuid_v7(delivery_operation_id)),
    binding_digest BYTEA NOT NULL CHECK (octet_length(binding_digest)=32),
    revoked_quantity INTEGER CHECK (revoked_quantity BETWEEN 1 AND 65535),
    recovery_generation NUMERIC(20,0) NOT NULL CHECK (recovery_generation BETWEEN 1 AND 18446744073709551615),
    decided_at BIGINT NOT NULL CHECK (decided_at > 0),
    CHECK (operation_id<>delivery_operation_id)
);
REVOKE ALL ON game_store_item_revocations FROM PUBLIC;
GRANT SELECT ON game_store_item_revocations TO oteryn_game_runtime, oteryn_game_control;
CREATE TRIGGER game_store_item_revocations_immutable BEFORE UPDATE OR DELETE ON game_store_item_revocations
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_store_item_revocations_no_truncate BEFORE TRUNCATE ON game_store_item_revocations
    EXECUTE FUNCTION game_character_reject_truncate();

-- Decide a revocation once and return the stored decision. No row: the request contradicts a
-- stored decision or delivery, or no recovery generation is active. The operation lock is the
-- one every delivery takes, so a delivery and its revocation cannot both succeed.
CREATE FUNCTION game_store_revoke_item(
    revocation UUID, delivery UUID, buyer UUID, entitlement TEXT, binding BYTEA, pieces INTEGER
) RETURNS TABLE(revoked INTEGER, generation TEXT, decided BIGINT)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE
    active NUMERIC;
    known BOOLEAN;
    matching BOOLEAN;
BEGIN
    PERFORM pg_advisory_xact_lock_shared(hashtextextended('oteryn:character-recovery-admission',0));
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||replace(delivery::text,'-',''),0));
    IF NOT EXISTS (SELECT 1 FROM public.game_store_item_revocations v
        WHERE v.operation_id=revocation OR v.delivery_operation_id=delivery) THEN
        SELECT CASE WHEN a.reconciled_at IS NOT NULL THEN a.recovery_generation END INTO active
            FROM public.game_character_recovery_admissions a ORDER BY a.recovery_generation DESC LIMIT 1;
        SELECT count(*)>0, coalesce(bool_and(r.account_id=buyer AND r.fulfilment_unit_id=entitlement),false)
            INTO known, matching FROM public.store_delivery_receipts r WHERE r.operation_id=delivery;
        IF active IS NULL OR (known AND NOT matching) THEN
            RETURN;
        END IF;
        INSERT INTO public.game_store_item_revocations
            VALUES (revocation,delivery,binding,CASE WHEN NOT known THEN pieces END,active,
                    floor(extract(epoch FROM statement_timestamp()))::bigint);
        IF NOT known THEN
            -- The existing fence: it closes the operation and releases what the purchase holds.
            INSERT INTO public.game_store_restore_conflicts(operation_id) VALUES (delivery)
                ON CONFLICT DO NOTHING;
        END IF;
    END IF;
    RETURN QUERY SELECT v.revoked_quantity,v.recovery_generation::text,v.decided_at
        FROM public.game_store_item_revocations v
        WHERE v.operation_id=revocation AND v.delivery_operation_id=delivery AND v.binding_digest=binding;
END $$;
REVOKE ALL ON FUNCTION game_store_revoke_item(UUID,UUID,UUID,TEXT,BYTEA,INTEGER) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_revoke_item(UUID,UUID,UUID,TEXT,BYTEA,INTEGER)
    TO oteryn_game_runtime, oteryn_game_control;

-- A delivery that read the fence before the revocation still finds the decision here.
CREATE FUNCTION game_store_revoked_delivery_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||replace(NEW.operation_id::text,'-',''),0));
    IF EXISTS (SELECT 1 FROM public.game_store_item_revocations v
        WHERE v.delivery_operation_id=NEW.operation_id AND v.revoked_quantity IS NOT NULL) THEN
        RAISE EXCEPTION 'Store operation was revoked before its delivery' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_store_revoked_delivery_guard() FROM PUBLIC;
CREATE TRIGGER store_revoked_delivery_guard BEFORE INSERT ON store_delivery_receipts
    FOR EACH ROW EXECUTE FUNCTION game_store_revoked_delivery_guard();
