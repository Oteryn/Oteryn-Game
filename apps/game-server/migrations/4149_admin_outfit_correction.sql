-- GPO-8 receipts. The same transaction writes the native appearance receipt
-- (including the complete before selection) and the owner-only projection.
CREATE TABLE game_admin_outfit_corrections (
    issuer_id TEXT NOT NULL CHECK (octet_length(issuer_id) BETWEEN 1 AND 128),
    operation_id UUID NOT NULL,
    intent_digest BYTEA NOT NULL CHECK (octet_length(intent_digest) = 32),
    snapshot_ref UUID NOT NULL UNIQUE
        REFERENCES game_character_appearance_receipts(appearance_occurrence_id),
    admin_id TEXT NOT NULL CHECK (octet_length(admin_id) BETWEEN 1 AND 128),
    account_id UUID NOT NULL,
    world_id UUID NOT NULL,
    reason_code TEXT NOT NULL,
    case_ref TEXT NOT NULL,
    evidence_ref TEXT NOT NULL,
    checked_entitlement_revision TEXT NOT NULL,
    projection_revision BIGINT NOT NULL CHECK (projection_revision > 0),
    completed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (issuer_id, operation_id)
);
REVOKE ALL ON game_admin_outfit_corrections FROM PUBLIC;
GRANT SELECT, INSERT ON game_admin_outfit_corrections TO oteryn_game_runtime;
GRANT SELECT ON game_admin_outfit_corrections TO oteryn_game_control;

-- Resolve only the authenticated outfit attempt held by the current route
-- owner. The owner calls this again inside its effect transaction.
-- The shared attempt tables and lock function are supplied by GPO-0 (3636).
CREATE FUNCTION game_admin_outfit_attempt_binding(p_request jsonb, p_agent text)
RETURNS TABLE(issuer text, intent_digest bytea, attempt_state text)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    locked text;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'character.outfit.correct'
       OR p_request->>'operation_version' IS DISTINCT FROM '1'
       OR to_regprocedure('public.game_admin_lock_effect_attempt(jsonb,text)') IS NULL THEN
        RETURN;
    END IF;
    locked := public.game_admin_lock_effect_attempt(p_request, p_agent);
    IF locked IS NULL OR locked NOT IN ('registered', 'recorded') THEN
        RETURN;
    END IF;
    RETURN QUERY
        SELECT c.issuer, decode(translate(c.intent_digest, '-_', '+/') || '=', 'base64'), locked
        FROM public.admin_effect_attempts a
        JOIN public.admin_effect_commands c USING (operation_id)
        WHERE a.request_id = (p_request->>'request_id')::uuid
          AND a.operation_id = (p_request->>'admin_operation_id')::uuid;
END
$$;

REVOKE ALL ON FUNCTION game_admin_outfit_attempt_binding(jsonb, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_outfit_attempt_binding(jsonb, text) TO oteryn_game_runtime;

-- GPO-0 recognizes generic ADM closure reasons. Character Appearance may
-- close only its own registered attempts with the five v1 native reasons.
CREATE FUNCTION game_admin_seal_outfit_refusal(p_request jsonb, p_agent text, p_code text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF p_code IS NULL OR p_code NOT IN (
        'APPEARANCE_COMBINATION_INVALID', 'APPEARANCE_NOT_REVERSIBLE', 'APPEARANCE_STATE_BUSY',
        'COSMETIC_NOT_ENTITLED', 'OUTFIT_UNKNOWN'
    ) OR NOT EXISTS (
        SELECT FROM public.game_admin_outfit_attempt_binding(p_request, p_agent) b
        WHERE b.attempt_state = 'registered'
    ) THEN
        RETURN false;
    END IF;
    UPDATE public.admin_effect_attempts
    SET state = 'no_effect', receipt = jsonb_build_object(
        'ledger_id', gen_random_uuid(), 'reason', p_code, 'closed_at', clock_timestamp()
    )
    WHERE request_id = (p_request->>'request_id')::uuid AND state = 'pending';
    RETURN FOUND;
END
$$;

REVOKE ALL ON FUNCTION game_admin_seal_outfit_refusal(jsonb, text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_seal_outfit_refusal(jsonb, text, text) TO oteryn_game_runtime;

CREATE TABLE game_admin_outfit_receipt_reads (
    request_id uuid PRIMARY KEY,
    issuer_id text NOT NULL,
    admin_id text NOT NULL,
    ledger_id uuid NOT NULL,
    read_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
REVOKE ALL ON game_admin_outfit_receipt_reads FROM PUBLIC;
GRANT SELECT, INSERT ON game_admin_outfit_receipt_reads TO oteryn_game_runtime;
GRANT SELECT ON game_admin_outfit_receipt_reads TO oteryn_game_control;
