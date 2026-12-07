-- GPO-12 owner preview. Runtime roles obtain no access at installation.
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
    BEFORE UPDATE OR DELETE ON game_gold_discrepancies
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
    IF NOT EXISTS (SELECT 1 FROM game_account_bank_entries WHERE entry_id = p_source) THEN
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

CREATE FUNCTION game_gold_correction_preview_refusal(p_code text) RETURNS jsonb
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
        RETURN game_gold_correction_preview_refusal('ADM_EXPIRED');
    END IF;
    IF (game_character_is_uuid_v7(p_world) AND game_character_is_uuid_v7(p_account)
        AND game_character_is_uuid_v7(p_bank_revision) AND game_character_is_uuid_v7(p_discrepancy)
        AND game_character_is_uuid_v7(p_source) AND game_character_is_uuid_v7(p_line)
        AND p_discrepancy_revision > 0) IS NOT TRUE THEN
        RETURN game_gold_correction_preview_refusal('ADM_INVALID_PARAMS');
    END IF;
    IF p_currency IS DISTINCT FROM 'GOLD' THEN
        RETURN game_gold_correction_preview_refusal('CURRENCY_UNSUPPORTED');
    END IF;
    -- Reject zero and out-of-range values before taking abs() or adding.
    IF (p_delta BETWEEN -999999999999 AND 999999999999 AND p_delta <> 0) IS NOT TRUE THEN
        RETURN game_gold_correction_preview_refusal('CORRECTION_LIMIT');
    END IF;

    SELECT * INTO bank FROM game_account_bank_balances
    WHERE world_id = p_world AND account_id = p_account FOR UPDATE NOWAIT;
    IF NOT FOUND THEN
        RETURN game_gold_correction_preview_refusal('LEDGER_PROVENANCE_UNVERIFIED');
    END IF;
    SELECT d.* INTO discrepancy FROM game_gold_discrepancies d
    JOIN game_account_bank_entries e ON e.entry_id = d.source_entry_id
    WHERE d.discrepancy_id = p_discrepancy AND d.source_entry_id = p_source
      AND e.world_id = p_world AND e.account_id = p_account
    FOR SHARE OF d NOWAIT;
    IF NOT FOUND THEN
        RETURN game_gold_correction_preview_refusal('LEDGER_PROVENANCE_UNVERIFIED');
    END IF;
    IF bank.last_entry_id IS DISTINCT FROM p_bank_revision OR discrepancy.revision <> p_discrepancy_revision THEN
        RETURN game_gold_correction_preview_refusal('ADM_PREVIEW_STALE');
    END IF;
    IF (p_delta > 0) IS DISTINCT FROM (discrepancy.direction = 'CREDIT') THEN
        RETURN game_gold_correction_preview_refusal('CORRECTION_LIMIT');
    END IF;
    IF abs(p_delta) > discrepancy.remaining_gold THEN
        RETURN game_gold_correction_preview_refusal('DISCREPANCY_ALLOWANCE_EXCEEDED');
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
        RETURN game_gold_correction_preview_refusal('UNHELD_BALANCE_INSUFFICIENT');
    END IF;
    IF p_delta > 0 AND p_delta > headroom THEN
        RETURN game_gold_correction_preview_refusal('BANK_HEADROOM_INSUFFICIENT');
    END IF;
    IF clock_timestamp() >= p_expires_at THEN
        RETURN game_gold_correction_preview_refusal('ADM_EXPIRED');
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
    RETURN game_gold_correction_preview_refusal('ADM_BUSY');
END
$$;

REVOKE ALL ON FUNCTION game_register_gold_discrepancy(uuid, text, bigint, text),
    game_gold_correction_preview_refusal(text),
    game_preview_gold_correction(uuid, uuid, text, bigint, uuid, uuid, bigint, uuid, uuid, timestamptz)
FROM PUBLIC;
