-- One final decision per Platform operation of the Store unit kind SERVICE. A
-- refusal is stored like a success, so the operation can never apply later.
-- The Character, World and purchase keys have no foreign key: an intent for a
-- Character or purchase that this store no longer has is refused, not stuck.
CREATE TABLE game_store_service_decisions (
    operation_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(operation_id)),
    operation_kind TEXT NOT NULL CHECK (operation_kind IN ('DELIVER', 'REVOKE_UNCLAIMED')),
    delivery_operation_id UUID REFERENCES game_store_service_decisions(operation_id)
        DEFERRABLE INITIALLY DEFERRED,
    account_id UUID CHECK (game_character_is_uuid_v7(account_id)),
    entitlement_id UUID CHECK (game_character_is_uuid_v7(entitlement_id)),
    purchase_request_id UUID CHECK (game_character_is_uuid_v7(purchase_request_id)),
    character_id UUID CHECK (game_character_is_uuid_v7(character_id)),
    world_id UUID CHECK (game_character_is_uuid_v7(world_id)),
    offer_key TEXT CHECK (octet_length(offer_key) BETWEEN 1 AND 128),
    catalog_revision TEXT CHECK (octet_length(catalog_revision) BETWEEN 1 AND 128),
    intent BYTEA CHECK (octet_length(intent) BETWEEN 1 AND 4096),
    binding_digest TEXT CHECK (binding_digest ~ '^[a-f0-9]{64}$'),
    outcome TEXT NOT NULL CHECK (outcome IN ('COMMITTED', 'REJECTED')),
    result_code TEXT NOT NULL,
    -- Platform answered 409 for this operation: the unit is refunded, there are no
    -- intent bytes, and nothing is ever published for it.
    local_only BOOLEAN NOT NULL DEFAULT false,
    recovery_generation NUMERIC(20,0) NOT NULL
        REFERENCES game_character_recovery_admissions(recovery_generation),
    decided_at BIGINT NOT NULL CHECK (decided_at > 0),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    CONSTRAINT store_service_decision_shape CHECK (CASE
        WHEN local_only THEN result_code = CASE operation_kind
                WHEN 'DELIVER' THEN 'STORE_LINE_REVOKED' ELSE 'STORE_OK' END
            AND num_nonnulls(delivery_operation_id, account_id, entitlement_id, purchase_request_id,
                character_id, world_id, offer_key, catalog_revision, intent, binding_digest) = 0
        WHEN operation_kind = 'DELIVER' THEN delivery_operation_id IS NULL
            AND num_nulls(account_id, entitlement_id, purchase_request_id, character_id, world_id,
                offer_key, catalog_revision, intent, binding_digest) = 0
        ELSE num_nulls(delivery_operation_id, account_id, entitlement_id, intent, binding_digest) = 0
            AND num_nonnulls(purchase_request_id, character_id, world_id, offer_key, catalog_revision) = 0
    END),
    CONSTRAINT store_service_decision_code CHECK (CASE
        WHEN outcome = 'COMMITTED' THEN result_code = 'STORE_OK'
        WHEN operation_kind = 'REVOKE_UNCLAIMED' THEN
            result_code IN ('STORE_LINE_ALREADY_CLAIMED', 'STORE_OPERATION_CONFLICT')
        ELSE result_code IN (
            'STORE_SERVICE_NAME_UNAVAILABLE', 'STORE_SERVICE_ALREADY_OWNED',
            'STORE_SERVICE_LIMIT_REACHED', 'STORE_SERVICE_TARGET_INELIGIBLE',
            'STORE_LINE_REVOKED', 'STORE_ACCOUNT_NOT_FOUND', 'STORE_GRANT_UNKNOWN',
            'STORE_INTENT_INVALID', 'STORE_UNSUPPORTED', 'STORE_OPERATION_CONFLICT')
    END),
    CONSTRAINT store_service_name_code CHECK (
        result_code <> 'STORE_SERVICE_NAME_UNAVAILABLE' OR offer_key = 'store:character-name-change'),
    -- Every purchase of a blessing adds a copy.
    CONSTRAINT store_service_owned_code CHECK (
        result_code <> 'STORE_SERVICE_ALREADY_OWNED' OR offer_key NOT LIKE 'store:blessing:%')
);
CREATE INDEX store_service_decision_delivery ON game_store_service_decisions(delivery_operation_id)
    WHERE delivery_operation_id IS NOT NULL;
CREATE INDEX store_service_decision_purchase ON game_store_service_decisions(purchase_request_id)
    WHERE purchase_request_id IS NOT NULL;
CREATE UNIQUE INDEX store_service_purchase_applied_once ON game_store_service_decisions(purchase_request_id)
    WHERE outcome = 'COMMITTED' AND operation_kind = 'DELIVER';
CREATE INDEX store_service_decision_generation ON game_store_service_decisions(recovery_generation);

-- The exact receipt bytes are the publication queue. After a restore a surviving
-- decision gets one more row for the new generation; its outcome never changes.
CREATE TABLE game_store_service_receipts (
    operation_id UUID NOT NULL REFERENCES game_store_service_decisions(operation_id),
    recovery_generation NUMERIC(20,0) NOT NULL
        REFERENCES game_character_recovery_admissions(recovery_generation),
    receipt BYTEA NOT NULL CHECK (octet_length(receipt) BETWEEN 1 AND 1024),
    acknowledged_at TIMESTAMPTZ,
    PRIMARY KEY (operation_id, recovery_generation)
);
CREATE INDEX store_service_receipt_generation ON game_store_service_receipts(recovery_generation);
CREATE INDEX store_service_receipt_pending ON game_store_service_receipts(operation_id)
    WHERE acknowledged_at IS NULL;

-- Only the runtime role writes. The restore tool uses a runtime login for these
-- decisions, because a reopened service also writes the effect tables, which
-- the control role must not own.
REVOKE ALL ON game_store_service_decisions, game_store_service_receipts FROM PUBLIC;
GRANT SELECT, INSERT ON game_store_service_decisions, game_store_service_receipts TO oteryn_game_runtime;
GRANT UPDATE(acknowledged_at) ON game_store_service_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_store_service_decisions, game_store_service_receipts TO oteryn_game_control;

CREATE FUNCTION game_store_service_receipt_history_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.acknowledged_at IS NULL AND NEW.acknowledged_at IS NOT NULL
        AND (to_jsonb(NEW) - 'acknowledged_at') = (to_jsonb(OLD) - 'acknowledged_at') THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'immutable Store service receipt' USING ERRCODE='23514';
END $$;
REVOKE ALL ON FUNCTION game_store_service_receipt_history_guard() FROM PUBLIC;
CREATE TRIGGER store_service_receipt_immutable BEFORE UPDATE OR DELETE ON game_store_service_receipts
    FOR EACH ROW EXECUTE FUNCTION game_store_service_receipt_history_guard();
CREATE TRIGGER store_service_receipt_no_truncate BEFORE TRUNCATE ON game_store_service_receipts
    EXECUTE FUNCTION game_character_reject_truncate();
CREATE TRIGGER store_service_decision_immutable BEFORE UPDATE OR DELETE ON game_store_service_decisions
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER store_service_decision_no_truncate BEFORE TRUNCATE ON game_store_service_decisions
    EXECUTE FUNCTION game_character_reject_truncate();

-- A paid rename lifts a namelock as a rename from the website does. Its proof is
-- the delivery of the same transaction.
ALTER TABLE game_enforcement_namelock_rename_receipts
    ALTER COLUMN rename_operation_id DROP NOT NULL,
    ADD COLUMN store_operation_id UUID REFERENCES store_delivery_receipts(operation_id)
        DEFERRABLE INITIALLY DEFERRED,
    ADD CONSTRAINT game_enforcement_namelock_rename_proof
        CHECK (num_nonnulls(rename_operation_id, store_operation_id) = 1);
CREATE INDEX game_enforcement_namelock_rename_receipts_store
    ON game_enforcement_namelock_rename_receipts(store_operation_id)
    WHERE store_operation_id IS NOT NULL;

-- An operation id belongs to one Store profile. A stored service decision also
-- closes the id for every later delivery receipt. The one decision that may stand
-- beside foreign evidence is the conflict that reports it.
CREATE FUNCTION game_store_service_operation_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE
    binding UUID;
    conflict BOOLEAN;
BEGIN
    IF TG_TABLE_NAME = 'game_store_claim_operations' THEN
        binding := NEW.claim_operation_id;
    ELSE
        binding := NEW.operation_id;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||replace(binding::text,'-',''),0));
    IF TG_TABLE_NAME = 'game_store_service_decisions' THEN
        IF NEW.result_code = 'STORE_OPERATION_CONFLICT' THEN
            RETURN NEW;
        END IF;
        SELECT EXISTS (SELECT 1 FROM public.game_store_claim_operations WHERE claim_operation_id=binding)
            OR EXISTS (SELECT 1 FROM public.game_store_premium_registrations WHERE operation_id=binding)
            OR EXISTS (SELECT 1 FROM public.game_store_restore_conflicts WHERE operation_id=binding)
            OR EXISTS (SELECT 1 FROM public.game_store_prey_operations WHERE operation_id=binding)
            OR (NEW.operation_kind='REVOKE_UNCLAIMED'
                AND EXISTS (SELECT 1 FROM public.store_delivery_receipts WHERE operation_id=binding))
            INTO conflict;
    ELSE
        SELECT EXISTS (SELECT 1 FROM public.game_store_service_decisions WHERE operation_id=binding)
            INTO conflict;
    END IF;
    IF conflict THEN
        RAISE EXCEPTION 'Store operation is already bound to a different decision' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_store_service_operation_guard() FROM PUBLIC;
DO $$ DECLARE name TEXT; BEGIN
    FOREACH name IN ARRAY ARRAY['store_delivery_receipts','game_store_claim_operations',
        'game_store_premium_registrations','game_store_restore_conflicts','game_store_prey_operations',
        'game_store_service_decisions']
    LOOP
        EXECUTE format('CREATE TRIGGER store_service_operation_guard BEFORE INSERT ON %I
            FOR EACH ROW EXECUTE FUNCTION game_store_service_operation_guard()', name);
    END LOOP;
END $$;

-- A commit carries the delivery row of the same transaction, which has its own
-- proof of the effect. A refusal carries none. Both carry their receipt.
CREATE FUNCTION game_store_service_decision_proof() RETURNS trigger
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
        d.xmin=pg_current_xact_id()::xid AND d.item_instance_id IS NULL
        AND d.account_id=NEW.account_id AND d.character_id=NEW.character_id AND d.world_id=NEW.world_id
        AND d.fulfilment_unit_id=NEW.entitlement_id::text
        AND d.recovery_generation=NEW.recovery_generation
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
REVOKE ALL ON FUNCTION game_store_service_decision_proof() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER store_service_decision_proven AFTER INSERT ON game_store_service_decisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_store_service_decision_proof();

CREATE FUNCTION game_store_service_receipt_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.game_store_service_decisions d
        WHERE d.operation_id=NEW.operation_id AND NOT d.local_only
          AND d.recovery_generation<=NEW.recovery_generation
    ) THEN
        RAISE EXCEPTION 'Store service receipt requires a published decision' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_service_receipt_proof() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER store_service_receipt_proven AFTER INSERT ON game_store_service_receipts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_store_service_receipt_proof();
