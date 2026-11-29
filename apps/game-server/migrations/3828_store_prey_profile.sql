-- Store v2 uses its own journal, decisions and receipt history. V1 rows and codecs
-- remain independent of the Prey profile.
CREATE TABLE IF NOT EXISTS game_store_prey_purchases (
    purchase_request_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(purchase_request_id)),
    recovery_generation NUMERIC(20,0) NOT NULL REFERENCES game_character_recovery_admissions(recovery_generation),
    request BYTEA NOT NULL CHECK (octet_length(request) BETWEEN 1 AND 1024),
    answer BYTEA CHECK (octet_length(answer) BETWEEN 1 AND 2048),
    delivery_operation_id UUID UNIQUE CHECK (game_character_is_uuid_v7(delivery_operation_id)),
    CHECK (answer IS NOT NULL OR delivery_operation_id IS NULL)
);

CREATE TABLE IF NOT EXISTS game_store_prey_operations (
    operation_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(operation_id)),
    entitlement_id UUID NOT NULL UNIQUE CHECK (game_character_is_uuid_v7(entitlement_id)),
    account_id UUID NOT NULL CHECK (game_character_is_uuid_v7(account_id)),
    character_id UUID NOT NULL CHECK (game_character_is_uuid_v7(character_id)),
    world_id UUID NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    intent BYTEA NOT NULL CHECK (octet_length(intent) BETWEEN 1 AND 4096),
    binding_digest TEXT NOT NULL CHECK (binding_digest ~ '^[a-f0-9]{64}$'),
    offer_key TEXT NOT NULL CHECK (offer_key IN
        ('store:permanent-prey-slot', 'store:prey-wildcard', 'store:prey-wildcard-pack-5')),
    quantity INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 65535),
    result_code TEXT NOT NULL CHECK (result_code IN (
        'STORE_OK', 'STORE_PREY_SLOT_ALREADY_OWNED', 'STORE_PREY_WILDCARD_LIMIT',
        'STORE_PREY_TARGET_INELIGIBLE', 'STORE_ACCOUNT_NOT_FOUND', 'STORE_GRANT_UNKNOWN',
        'STORE_INTENT_INVALID', 'STORE_UNSUPPORTED'
    )),
    recovery_generation NUMERIC(20,0) NOT NULL REFERENCES game_character_recovery_admissions(recovery_generation),
    decided_at BIGINT NOT NULL CHECK (decided_at > 0),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id()
);

CREATE TABLE IF NOT EXISTS game_store_prey_receipts (
    operation_id UUID NOT NULL REFERENCES game_store_prey_operations(operation_id),
    recovery_generation NUMERIC(20,0) NOT NULL REFERENCES game_character_recovery_admissions(recovery_generation),
    receipt BYTEA NOT NULL CHECK (octet_length(receipt) BETWEEN 1 AND 1024),
    decision_digest TEXT NOT NULL CHECK (decision_digest ~ '^[a-f0-9]{64}$'),
    published_in_generation NUMERIC(20,0) CHECK (published_in_generation >= recovery_generation),
    PRIMARY KEY (operation_id, recovery_generation)
);

CREATE INDEX IF NOT EXISTS store_prey_purchases_generation
    ON game_store_prey_purchases(recovery_generation);
CREATE INDEX IF NOT EXISTS store_prey_operations_world ON game_store_prey_operations(world_id,operation_id);
CREATE INDEX IF NOT EXISTS store_prey_operations_generation
    ON game_store_prey_operations(recovery_generation);
CREATE INDEX IF NOT EXISTS store_prey_receipts_generation
    ON game_store_prey_receipts(recovery_generation);

REVOKE ALL ON game_store_prey_purchases, game_store_prey_operations, game_store_prey_receipts FROM PUBLIC;
GRANT SELECT, INSERT ON game_store_prey_purchases, game_store_prey_operations, game_store_prey_receipts
    TO oteryn_game_runtime;
GRANT UPDATE(answer, delivery_operation_id) ON game_store_prey_purchases TO oteryn_game_runtime;
GRANT UPDATE(published_in_generation) ON game_store_prey_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_store_prey_purchases, game_store_prey_operations, game_store_prey_receipts
    TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_store_prey_history_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF TG_TABLE_NAME = 'game_store_prey_purchases' THEN
            IF OLD.answer IS NULL AND NEW.answer IS NOT NULL
                AND (to_jsonb(NEW) - 'answer' - 'delivery_operation_id')
                    = (to_jsonb(OLD) - 'answer' - 'delivery_operation_id') THEN
                RETURN NEW;
            END IF;
        ELSIF TG_TABLE_NAME = 'game_store_prey_receipts' THEN
            IF NEW.published_in_generation IS NOT NULL
                AND (OLD.published_in_generation IS NULL OR NEW.published_in_generation >= OLD.published_in_generation)
                AND (to_jsonb(NEW) - 'published_in_generation') = (to_jsonb(OLD) - 'published_in_generation') THEN
                RETURN NEW;
            END IF;
        END IF;
    END IF;
    RAISE EXCEPTION 'immutable Prey Store evidence' USING ERRCODE='23514';
END $$;
REVOKE ALL ON FUNCTION game_store_prey_history_guard() FROM PUBLIC;

DO $$ DECLARE name TEXT; BEGIN
    FOREACH name IN ARRAY ARRAY['game_store_prey_purchases','game_store_prey_operations','game_store_prey_receipts']
    LOOP
        EXECUTE format('DROP TRIGGER IF EXISTS store_prey_immutable ON %I', name);
        EXECUTE format('CREATE TRIGGER store_prey_immutable BEFORE UPDATE OR DELETE ON %I
            FOR EACH ROW EXECUTE FUNCTION game_store_prey_history_guard()', name);
        EXECUTE format('DROP TRIGGER IF EXISTS store_prey_no_truncate ON %I', name);
        EXECUTE format('CREATE TRIGGER store_prey_no_truncate BEFORE TRUNCATE ON %I
            EXECUTE FUNCTION game_character_reject_truncate()', name);
    END LOOP;
END $$;

-- Keep the original owning key and historical character even if that character
-- changes portfolios. The slot primary key still serializes all slot owners.
ALTER TABLE game_account_prey_unlocks
    DROP CONSTRAINT IF EXISTS game_account_prey_unlocks_claiming_character_id_fkey,
    DROP CONSTRAINT IF EXISTS game_account_prey_unlocks_source_check,
    ADD COLUMN IF NOT EXISTS store_operation_id UUID UNIQUE REFERENCES game_store_prey_operations(operation_id);
ALTER TABLE game_account_prey_unlocks ADD CONSTRAINT game_account_prey_unlocks_source_check CHECK (
    (source = 'STORE_CLAIM' AND store_operation_id IS NULL)
    OR (source = 'STORE_DELIVER' AND target = 3 AND store_operation_id IS NOT NULL)
);

CREATE OR REPLACE FUNCTION game_store_prey_grant_slot(operation UUID) RETURNS void
LANGUAGE sql SECURITY DEFINER STRICT SET search_path=pg_catalog,public AS $$
    INSERT INTO public.game_account_prey_unlocks(
        account_id,world_id,unlock_kind,target,source,claiming_character_id,store_operation_id
    )
    SELECT account_id,world_id,'PREY_SLOT_PERMANENT',3,'STORE_DELIVER',character_id,operation_id
    FROM public.game_store_prey_operations
    WHERE operation_id=operation AND offer_key='store:permanent-prey-slot'
        AND result_code='STORE_OK' AND quantity=1 AND created_xact_id=pg_current_xact_id();
$$;
REVOKE ALL ON FUNCTION game_store_prey_grant_slot(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_prey_grant_slot(UUID) TO oteryn_game_runtime;

-- Retain the existing earning/spend checks and add an all-or-zero Store credit.
ALTER TABLE game_account_prey_wildcard_entries DROP CONSTRAINT IF EXISTS prey_wildcard_entry_values;
ALTER TABLE game_account_prey_wildcard_entries ADD CONSTRAINT prey_wildcard_entry_values CHECK (
    balance_before BETWEEN 0 AND 52 AND balance_after BETWEEN 0 AND 52
    AND (previous_claim_id IS NOT NULL OR balance_before=0)
    AND (
        (kind='DAILY_REWARD' AND requested IN (1,2,3)
            AND credited=least(requested,52-balance_before) AND balance_after=balance_before+credited)
        OR (kind='SPEND' AND requested BETWEEN 1 AND 15 AND credited=0 AND balance_after=balance_before-requested)
        OR (kind='STORE' AND requested IN (1,5) AND credited=requested AND balance_after=balance_before+credited)
    )
);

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
    ) THEN
        RAISE EXCEPTION 'Store wildcard requires its atomic delivery decision' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_prey_wildcard_proof() FROM PUBLIC;
DROP TRIGGER IF EXISTS store_prey_wildcard_proven ON game_account_prey_wildcard_entries;
CREATE CONSTRAINT TRIGGER store_prey_wildcard_proven AFTER INSERT ON game_account_prey_wildcard_entries
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.kind='STORE')
    EXECUTE FUNCTION game_store_prey_wildcard_proof();

-- Serialize stable IDs across profiles without modifying retained v1 evidence.
CREATE OR REPLACE FUNCTION game_store_prey_profile_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE
    binding UUID;
    conflict BOOLEAN;
BEGIN
    IF TG_TABLE_NAME IN ('store_purchase_requests', 'game_store_prey_purchases') THEN
        binding := NEW.purchase_request_id;
        PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:store-purchase-profile:'||binding::text,0));
        IF TG_TABLE_NAME='store_purchase_requests' THEN
            SELECT EXISTS (SELECT 1 FROM public.game_store_prey_purchases WHERE purchase_request_id=binding) INTO conflict;
        ELSE
            SELECT EXISTS (SELECT 1 FROM public.store_purchase_requests WHERE purchase_request_id=binding) INTO conflict;
        END IF;
    ELSE
        IF TG_TABLE_NAME='game_store_claim_operations' THEN
            binding := NEW.claim_operation_id;
        ELSE
            binding := NEW.operation_id;
        END IF;
        PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||replace(binding::text,'-',''),0));
        IF TG_TABLE_NAME='game_store_prey_operations' THEN
            SELECT EXISTS (SELECT 1 FROM public.store_delivery_receipts WHERE operation_id=binding)
                OR EXISTS (SELECT 1 FROM public.game_store_claim_operations WHERE claim_operation_id=binding)
                OR EXISTS (SELECT 1 FROM public.game_store_premium_registrations WHERE operation_id=binding)
                OR EXISTS (SELECT 1 FROM public.game_store_restore_conflicts WHERE operation_id=binding)
                INTO conflict;
        ELSE
            SELECT EXISTS (SELECT 1 FROM public.game_store_prey_operations WHERE operation_id=binding) INTO conflict;
        END IF;
    END IF;
    IF conflict THEN
        RAISE EXCEPTION 'Store operation is already bound to a different profile' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_store_prey_profile_guard() FROM PUBLIC;
DO $$ DECLARE name TEXT; BEGIN
    FOREACH name IN ARRAY ARRAY['store_purchase_requests','game_store_prey_purchases','store_delivery_receipts',
        'game_store_claim_operations','game_store_premium_registrations','game_store_restore_conflicts','game_store_prey_operations']
    LOOP
        EXECUTE format('DROP TRIGGER IF EXISTS store_prey_profile_guard ON %I', name);
        EXECUTE format('CREATE TRIGGER store_prey_profile_guard BEFORE INSERT ON %I
            FOR EACH ROW EXECUTE FUNCTION game_store_prey_profile_guard()', name);
    END LOOP;
END $$;
