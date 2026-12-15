-- GPO-12 Bank and Gold Ledger owner functions. Runtime roles obtain no access at installation.
CREATE TABLE game_gold_discrepancies (
    discrepancy_id uuid PRIMARY KEY DEFAULT uuidv7() CHECK (game_character_is_uuid_v7(discrepancy_id)),
    source_entry_id uuid NOT NULL UNIQUE REFERENCES game_account_bank_entries(entry_id),
    direction text NOT NULL CHECK (direction IN ('CREDIT', 'DEBIT')),
    maximum_gold bigint NOT NULL CHECK (maximum_gold BETWEEN 1 AND 999999999999),
    remaining_gold bigint NOT NULL CHECK (remaining_gold BETWEEN 0 AND maximum_gold),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    evidence_ref text NOT NULL CHECK (octet_length(evidence_ref) BETWEEN 1 AND 256 AND evidence_ref ~ '[^[:space:]]'),
    verified_by name NOT NULL DEFAULT session_user,
    verified_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
REVOKE ALL ON game_gold_discrepancies FROM PUBLIC;
CREATE TRIGGER game_gold_discrepancy_immutable
    BEFORE DELETE ON game_gold_discrepancies
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_gold_discrepancy_no_truncate
    BEFORE TRUNCATE ON game_gold_discrepancies
    FOR EACH STATEMENT EXECUTE FUNCTION game_character_reject_truncate();

-- The Game ledger reviewer vouches for the discrepancy and its bound. The
-- source row independently proves its account/world and is already immutable.
CREATE FUNCTION game_register_gold_discrepancy(
    p_source uuid, p_direction text, p_maximum bigint, p_evidence_ref text
) RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    retained game_gold_discrepancies;
BEGIN
    IF (p_direction IN ('CREDIT', 'DEBIT')
        AND p_maximum BETWEEN 1 AND 999999999999
        AND octet_length(p_evidence_ref) BETWEEN 1 AND 256
        AND p_evidence_ref ~ '[^[:space:]]') IS NOT TRUE THEN
        RAISE EXCEPTION 'Invalid discrepancy verification' USING ERRCODE = '22023';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM game_account_bank_entries
                   WHERE entry_id = p_source AND gold_correction_receipt_id IS NULL) THEN
        RAISE EXCEPTION 'Discrepancy requires an existing Game bank ledger entry'
            USING ERRCODE = '23503';
    END IF;

    INSERT INTO game_gold_discrepancies (source_entry_id, direction, maximum_gold, remaining_gold, evidence_ref)
    VALUES (p_source, p_direction, p_maximum, p_maximum, p_evidence_ref)
    ON CONFLICT (source_entry_id) DO NOTHING
    RETURNING * INTO retained;

    IF NOT FOUND THEN
        SELECT * INTO STRICT retained FROM game_gold_discrepancies WHERE source_entry_id = p_source;
        IF (retained.direction, retained.maximum_gold) IS DISTINCT FROM (p_direction, p_maximum) THEN
            RAISE EXCEPTION 'Discrepancy conflicts with the canonical verification'
                USING ERRCODE = '23505';
        END IF;
    END IF;
    RETURN retained.discrepancy_id;
END
$$;

CREATE FUNCTION game_gold_correction_refusal(p_code text) RETURNS jsonb
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT jsonb_build_object(
        'status', CASE WHEN p_code = 'ADM_EXPIRED' THEN 'expired' ELSE 'rejected' END,
        'result', NULL,
        'error', jsonb_build_object('code', p_code, 'retryable', p_code = 'ADM_BUSY')
    )
$$;

-- The bank row is the lock shared by existing bank and reservation writers.
-- Read current holds and headroom only after acquiring that lock.
CREATE FUNCTION game_preview_gold_correction(
    p_world uuid, p_account uuid, p_currency text, p_delta bigint,
    p_bank_revision uuid, p_discrepancy uuid, p_discrepancy_revision bigint,
    p_source uuid, p_line uuid, p_expires_at timestamptz
) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    bank game_account_bank_balances;
    discrepancy game_gold_discrepancies;
    held bigint;
    headroom bigint;
BEGIN
    IF (isfinite(p_expires_at) AND clock_timestamp() < p_expires_at) IS NOT TRUE THEN
        RETURN game_gold_correction_refusal('ADM_EXPIRED');
    END IF;
    IF (game_character_is_uuid_v7(p_world) AND game_character_is_uuid_v7(p_account)
        AND game_character_is_uuid_v7(p_bank_revision) AND game_character_is_uuid_v7(p_discrepancy)
        AND game_character_is_uuid_v7(p_source) AND game_character_is_uuid_v7(p_line)
        AND p_discrepancy_revision > 0) IS NOT TRUE THEN
        RETURN game_gold_correction_refusal('ADM_INVALID_PARAMS');
    END IF;
    IF p_currency IS DISTINCT FROM 'GOLD' THEN
        RETURN game_gold_correction_refusal('CURRENCY_UNSUPPORTED');
    END IF;
    -- Reject zero and out-of-range values before taking abs() or adding.
    IF (p_delta BETWEEN -999999999999 AND 999999999999 AND p_delta <> 0) IS NOT TRUE THEN
        RETURN game_gold_correction_refusal('CORRECTION_LIMIT');
    END IF;

    SELECT * INTO bank FROM game_account_bank_balances
    WHERE world_id = p_world AND account_id = p_account FOR UPDATE NOWAIT;
    IF NOT FOUND THEN
        RETURN game_gold_correction_refusal('LEDGER_PROVENANCE_UNVERIFIED');
    END IF;
    SELECT d.* INTO discrepancy FROM game_gold_discrepancies d
    JOIN game_account_bank_entries e ON e.entry_id = d.source_entry_id
    WHERE d.discrepancy_id = p_discrepancy AND d.source_entry_id = p_source
      AND e.world_id = p_world AND e.account_id = p_account
    FOR SHARE OF d NOWAIT;
    IF NOT FOUND THEN
        RETURN game_gold_correction_refusal('LEDGER_PROVENANCE_UNVERIFIED');
    END IF;
    IF bank.last_entry_id IS DISTINCT FROM p_bank_revision OR discrepancy.revision <> p_discrepancy_revision THEN
        RETURN game_gold_correction_refusal('ADM_PREVIEW_STALE');
    END IF;
    IF (p_delta > 0) IS DISTINCT FROM (discrepancy.direction = 'CREDIT') THEN
        RETURN game_gold_correction_refusal('CORRECTION_LIMIT');
    END IF;
    IF abs(p_delta) > discrepancy.remaining_gold THEN
        RETURN game_gold_correction_refusal('DISCREPANCY_ALLOWANCE_EXCEEDED');
    END IF;

    SELECT coalesce(sum(amount), 0)::bigint INTO held
    FROM game_bazaar_gold_holds
    WHERE buyer_account_id = p_account AND world_id = p_world AND amount > 0;
    headroom := game_account_bank_credit_headroom(p_account, p_world);
    -- The Bazaar balance trigger applies its lower ceiling to outgoing
    -- holds as well as incoming reservations.
    IF held > 0 THEN
        headroom := least(headroom, greatest(0, 999999999999 - bank.balance));
    END IF;
    IF p_delta < 0 AND -p_delta > bank.balance - held THEN
        RETURN game_gold_correction_refusal('UNHELD_BALANCE_INSUFFICIENT');
    END IF;
    IF p_delta > 0 AND p_delta > headroom THEN
        RETURN game_gold_correction_refusal('BANK_HEADROOM_INSUFFICIENT');
    END IF;
    IF clock_timestamp() >= p_expires_at THEN
        RETURN game_gold_correction_refusal('ADM_EXPIRED');
    END IF;

    RETURN jsonb_build_object('status', 'previewed', 'error', NULL, 'result', jsonb_build_object(
        'bank_revision', bank.last_entry_id,
        'discrepancy_id', discrepancy.discrepancy_id,
        'discrepancy_revision', discrepancy.revision::text,
        'source_ledger_entry_ref', discrepancy.source_entry_id,
        'correction_line_id', p_line,
        'classification', CASE discrepancy.direction
            WHEN 'CREDIT' THEN 'CORRECTION_CREDIT' ELSE 'CORRECTION_DEBIT' END,
        'delta_gold', p_delta,
        'balance_before', bank.balance,
        'balance_after', bank.balance + p_delta,
        'held_gold', held,
        'credit_headroom', headroom,
        'remaining_allowance_before', discrepancy.remaining_gold,
        'remaining_allowance_after', discrepancy.remaining_gold - abs(p_delta)
    ));
EXCEPTION WHEN lock_not_available THEN
    RETURN game_gold_correction_refusal('ADM_BUSY');
END
$$;

REVOKE ALL ON FUNCTION game_register_gold_discrepancy(uuid, text, bigint, text),
    game_gold_correction_refusal(text),
    game_preview_gold_correction(uuid, uuid, text, bigint, uuid, uuid, bigint, uuid, uuid, timestamptz)
FROM PUBLIC;

-- The correction receipt also identifies the compensating entry in the
-- existing Account/World bank chain. No Character is an actor on this cause.
CREATE TABLE game_gold_correction_receipts (
    receipt_id uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(receipt_id)),
    issuer text NOT NULL,
    operation_id uuid NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    intent_digest bytea NOT NULL CHECK (octet_length(intent_digest) = 32),
    intent jsonb NOT NULL,
    authorization_ref text NOT NULL,
    line_id uuid NOT NULL UNIQUE,
    discrepancy_id uuid NOT NULL REFERENCES game_gold_discrepancies,
    prior_discrepancy_revision bigint NOT NULL,
    preview jsonb NOT NULL,
    result jsonb NOT NULL,
    expires_at timestamptz NOT NULL CHECK (isfinite(expires_at)),
    recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE (issuer, operation_id),
    UNIQUE (discrepancy_id, prior_discrepancy_revision)
);
REVOKE ALL ON game_gold_correction_receipts FROM PUBLIC;
CREATE TRIGGER game_gold_correction_receipt_immutable
    BEFORE UPDATE OR DELETE ON game_gold_correction_receipts
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_gold_correction_receipt_no_truncate
    BEFORE TRUNCATE ON game_gold_correction_receipts
    FOR EACH STATEMENT EXECUTE FUNCTION game_character_reject_truncate();

ALTER TABLE game_account_bank_entries
    ADD COLUMN gold_correction_receipt_id uuid REFERENCES game_gold_correction_receipts,
    ALTER COLUMN acting_character_id DROP NOT NULL,
    ADD CONSTRAINT game_bank_gold_correction_cause CHECK (
        CASE WHEN gold_correction_receipt_id IS NULL THEN acting_character_id IS NOT NULL
        ELSE kind IS NULL AND gold_correction_receipt_id = entry_id AND acting_character_id IS NULL
            AND num_nonnulls(transaction_id, fee_transaction_id, npc_trade_transaction_id,
                house_operation_id, guild_operation_id, market_transaction_id,
                house_rent_payment_id, bazaar_operation_id, house_sale_event, coin_event_id,
                guild_kind, market_kind, house_rent_kind, bazaar_kind, house_sale_kind,
                coin_delta, escrow_before, escrow_after, recipient_character_id, counterpart_entry_id) = 0
            AND previous_entry_id IS NOT NULL AND abs(balance_after - balance_before) = amount
        END
    );

CREATE UNIQUE INDEX game_bank_gold_correction_receipt
    ON game_account_bank_entries(gold_correction_receipt_id) WHERE gold_correction_receipt_id IS NOT NULL;

-- Preserve the existing checks verbatim for all older causes.
DO $migration$
DECLARE
    name text;
    prior text;
BEGIN
    FOREACH name IN ARRAY ARRAY['game_account_bank_entries_one_reference',
        'game_account_bank_entries_guild_reference', 'game_account_bank_entries_house_value'] LOOP
        SELECT pg_get_expr(conbin, conrelid) INTO STRICT prior
        FROM pg_constraint WHERE conrelid = 'game_account_bank_entries'::regclass AND conname = name;
        EXECUTE format('ALTER TABLE game_account_bank_entries DROP CONSTRAINT %I', name);
        EXECUTE format('ALTER TABLE game_account_bank_entries ADD CONSTRAINT %I
            CHECK (gold_correction_receipt_id IS NOT NULL OR (%s))', name, prior);
    END LOOP;
END
$migration$;

CREATE FUNCTION game_gold_discrepancy_consume_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF (to_jsonb(NEW) - ARRAY['remaining_gold','revision'])
            IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['remaining_gold','revision'])
        OR NEW.revision <> OLD.revision + 1
        OR NEW.remaining_gold >= OLD.remaining_gold
        OR NOT EXISTS (SELECT 1 FROM game_gold_correction_receipts r
            WHERE r.discrepancy_id = OLD.discrepancy_id AND r.prior_discrepancy_revision = OLD.revision
              AND r.created_xact_id = pg_current_xact_id()
              AND (r.preview->>'remaining_allowance_before')::bigint = OLD.remaining_gold
              AND (r.preview->>'remaining_allowance_after')::bigint = NEW.remaining_gold
              AND abs((r.preview->>'delta_gold')::bigint) = OLD.remaining_gold - NEW.remaining_gold)
    THEN
        RAISE EXCEPTION 'Gold discrepancy allowance requires its exact same-transaction correction'
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_gold_discrepancy_consume
    BEFORE UPDATE ON game_gold_discrepancies
    FOR EACH ROW EXECUTE FUNCTION game_gold_discrepancy_consume_guard();

CREATE FUNCTION game_gold_correction_receipt_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF clock_timestamp() >= NEW.expires_at THEN
        RAISE EXCEPTION 'Gold correction expired before commit' USING ERRCODE = 'OTG12';
    END IF;
    IF NEW.created_xact_id <> pg_current_xact_id() OR NOT EXISTS (
        SELECT 1 FROM game_account_bank_entries e
        JOIN game_account_bank_balances b ON b.account_id = e.account_id AND b.world_id = e.world_id
        JOIN game_gold_discrepancies d ON d.discrepancy_id = NEW.discrepancy_id
        WHERE e.entry_id = NEW.receipt_id AND e.gold_correction_receipt_id = NEW.receipt_id
          AND e.created_xact_id = pg_current_xact_id() AND b.last_entry_id = e.entry_id
          AND e.account_id = (NEW.intent->>'account_ref')::uuid AND e.world_id = (NEW.intent->>'world_id')::uuid
          AND e.previous_entry_id = (NEW.preview->>'bank_revision')::uuid
          AND e.balance_before = (NEW.preview->>'balance_before')::bigint
          AND e.balance_after = (NEW.preview->>'balance_after')::bigint
          AND e.balance_after - e.balance_before = (NEW.preview->>'delta_gold')::bigint
          AND d.source_entry_id = (NEW.preview->>'source_ledger_entry_ref')::uuid
          AND d.revision = NEW.prior_discrepancy_revision + 1
          AND d.remaining_gold = (NEW.preview->>'remaining_allowance_after')::bigint
    ) THEN
        RAISE EXCEPTION 'Gold correction receipt requires its bank entry, balance and discrepancy revision'
            USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER game_gold_correction_receipt_proof
    AFTER INSERT ON game_gold_correction_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_gold_correction_receipt_proven();

-- GPO-0 integration seam. The Game caller must have authenticated the exact
-- intent and locked current requester and approver authority, approval and
-- preview evidence on this transaction before entering. No service role
-- can execute this function, and it does not elevate the caller's privileges.
CREATE FUNCTION game_apply_authorized_gold_correction(
    p_issuer text, p_operation uuid, p_intent_digest bytea, p_authorization_ref text,
    p_world uuid, p_account uuid, p_currency text, p_delta bigint, p_bank_revision uuid,
    p_discrepancy uuid, p_discrepancy_revision bigint, p_source uuid, p_line uuid,
    p_expires_at timestamptz, p_approved_preview jsonb
) RETURNS jsonb
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp SET lock_timeout = '100ms' AS $$
DECLARE
    retained game_gold_correction_receipts;
    intent jsonb;
    current_preview jsonb;
    impact jsonb;
    entry uuid;
    body jsonb;
BEGIN
    IF (octet_length(p_issuer) BETWEEN 1 AND 128 AND p_issuer ~ '[^[:space:]]'
        AND game_character_is_uuid_v7(p_operation) AND octet_length(p_intent_digest) = 32
        AND octet_length(p_authorization_ref) BETWEEN 1 AND 256 AND p_authorization_ref ~ '[^[:space:]]'
        AND game_character_is_uuid_v7(p_line)) IS NOT TRUE THEN
        RETURN game_gold_correction_refusal('ADM_INVALID_PARAMS');
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended(
        jsonb_build_array('gold-correction-operation', p_issuer, p_operation)::text, 0)) THEN
        RETURN game_gold_correction_refusal('ADM_BUSY');
    END IF;

    intent := jsonb_build_object('world_id', p_world, 'account_ref', p_account,
        'currency', p_currency, 'delta_gold', p_delta, 'bank_revision', p_bank_revision,
        'discrepancy_id', p_discrepancy, 'discrepancy_revision', p_discrepancy_revision::text,
        'source_ledger_entry_ref', p_source, 'correction_line_id', p_line);
    SELECT * INTO retained FROM game_gold_correction_receipts
    WHERE issuer = p_issuer AND operation_id = p_operation;
    IF FOUND THEN
        IF (retained.intent_digest, retained.intent, retained.preview)
            IS DISTINCT FROM (p_intent_digest, intent, p_approved_preview) THEN
            RETURN game_gold_correction_refusal('ADM_IDEMPOTENCY_CONFLICT');
        END IF;
        RETURN retained.result;
    END IF;

    IF (isfinite(p_expires_at) AND clock_timestamp() < p_expires_at) IS NOT TRUE THEN
        RETURN game_gold_correction_refusal('ADM_EXPIRED');
    END IF;
    IF NOT pg_try_advisory_xact_lock(hashtextextended('gold-correction-line:' || p_line::text, 0)) THEN
        RETURN game_gold_correction_refusal('ADM_BUSY');
    END IF;
    IF EXISTS (SELECT 1 FROM game_gold_correction_receipts WHERE line_id = p_line) THEN
        RETURN game_gold_correction_refusal('CORRECTION_ALREADY_APPLIED');
    END IF;

    -- Account closure locks this same account row before transitioning.
    PERFORM 1 FROM game_character_account_guards WHERE account_id = p_account FOR SHARE NOWAIT;
    IF NOT FOUND THEN
        RETURN game_gold_correction_refusal('LEDGER_PROVENANCE_UNVERIFIED');
    END IF;
    IF game_account_closure_closed(p_account) THEN
        RETURN game_gold_correction_refusal('ADM_PRECONDITION_FAILED');
    END IF;
    current_preview := game_preview_gold_correction(p_world, p_account, p_currency, p_delta,
        p_bank_revision, p_discrepancy, p_discrepancy_revision, p_source, p_line, p_expires_at);
    IF current_preview->>'status' IS DISTINCT FROM 'previewed' THEN
        RETURN current_preview;
    END IF;
    impact := current_preview->'result';
    IF impact IS DISTINCT FROM p_approved_preview THEN
        RETURN game_gold_correction_refusal('ADM_PREVIEW_STALE');
    END IF;
    IF p_discrepancy_revision = 9223372036854775807 THEN
        RETURN game_gold_correction_refusal('CORRECTION_LIMIT');
    END IF;

    entry := uuidv7();
    body := jsonb_build_object('status', 'committed', 'error', NULL, 'result', jsonb_build_object(
        'prior_bank_revision', p_bank_revision,
        'resulting_bank_revision', entry,
        'delta_gold', p_delta,
        'balance_before', impact->'balance_before',
        'balance_after', impact->'balance_after',
        'gold_ledger_entry_ref', entry
    ));
    INSERT INTO game_gold_correction_receipts (receipt_id, issuer, operation_id, intent_digest,
        intent, authorization_ref, line_id, discrepancy_id, prior_discrepancy_revision, preview, result, expires_at)
    VALUES (entry, p_issuer, p_operation, p_intent_digest, intent, p_authorization_ref,
        p_line, p_discrepancy, p_discrepancy_revision, impact, body, p_expires_at);

    INSERT INTO game_account_bank_entries (entry_id, gold_correction_receipt_id, account_id,
        world_id, amount, balance_before, balance_after, previous_entry_id)
    VALUES (entry, entry, p_account, p_world, abs(p_delta),
        (impact->>'balance_before')::bigint, (impact->>'balance_after')::bigint, p_bank_revision);
    UPDATE game_account_bank_balances SET balance = (impact->>'balance_after')::bigint, last_entry_id = entry
    WHERE account_id = p_account AND world_id = p_world;
    UPDATE game_gold_discrepancies SET remaining_gold = (impact->>'remaining_allowance_after')::bigint,
        revision = revision + 1 WHERE discrepancy_id = p_discrepancy;
    RETURN body;
EXCEPTION WHEN lock_not_available THEN
    RETURN game_gold_correction_refusal('ADM_BUSY');
END
$$;

REVOKE ALL ON FUNCTION game_apply_authorized_gold_correction(
    text, uuid, bytea, text, uuid, uuid, text, bigint, uuid, uuid, bigint, uuid, uuid, timestamptz, jsonb),
    game_gold_discrepancy_consume_guard(), game_gold_correction_receipt_proven()
FROM PUBLIC;
