-- `oteryn-game-ops character restore` runs as the control role. Reads and
-- functions that the integrity check gained later were granted to the runtime
-- role only, and migration 0007 removed the direct successor INSERT, so the
-- restore could not complete with the documented login.

-- The integrity check: its Bazaar proofs and the Feroxa raid history.
GRANT EXECUTE ON FUNCTION game_bazaar_escrows_invalid(), game_bazaar_holds_invalid(),
    game_bazaar_bank_invalid() TO oteryn_game_control;
GRANT SELECT ON game_world_raid_firings TO oteryn_game_control;

-- Admit the one successor of the current admission together with the notice that
-- Platform must record; until then no further successor is admitted. There is
-- still no direct INSERT on the admissions. The function checks the predecessor
-- against the database chain only: it cannot see the fence file outside the
-- database, so the caller answers for that one. It returns FALSE, and writes
-- nothing, when the current admission is not the named predecessor, has another
-- scope or issuer, does not have the given digest, was issued later than the
-- successor, or still waits for its own notice, and when the notice does not name
-- this event and these generations.
CREATE FUNCTION game_character_admit_successor_recovery(
    p_authority_scope_id TEXT, p_recovery_event_id UUID, p_predecessor_generation NUMERIC,
    p_predecessor_digest BYTEA, p_issued_at NUMERIC, p_issuer_identity TEXT, p_notice TEXT
) RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_current game_character_recovery_admissions%ROWTYPE;
BEGIN
    -- The gate of every command fence check. The row lock also waits for the
    -- writers that hold only the admission row.
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:character-recovery-admission', 0));
    SELECT * INTO v_current FROM game_character_recovery_admissions
     ORDER BY recovery_generation DESC LIMIT 1 FOR UPDATE;
    -- The digest is the SHA-256 of the canonical fence record, so it covers
    -- every field of the predecessor, its own predecessor digest included.
    IF NOT FOUND OR (
        v_current.recovery_generation = p_predecessor_generation
        AND v_current.authority_scope_id = p_authority_scope_id
        AND v_current.issuer_identity = p_issuer_identity
        AND v_current.issued_at <= p_issued_at
        AND (p_notice::jsonb ->> 'restore_event_id')::uuid = p_recovery_event_id
        AND (p_notice::jsonb ->> 'restored_generation')::numeric = v_current.recovery_generation
        AND (p_notice::jsonb ->> 'new_recovery_generation')::numeric = v_current.recovery_generation + 1
        AND p_predecessor_digest = sha256(convert_to(format(
            E'CHARACTER_RESTORE_NONROLLBACK_FENCE_V1\nscope=%s\ngeneration=%s\nevent=%s\npredecessor=%s\npredecessor_digest=%s\nissued_at=%s\nissuer=%s\n',
            v_current.authority_scope_id, v_current.recovery_generation,
            replace(v_current.recovery_event_id::text, '-', ''), v_current.predecessor_generation,
            coalesce(encode(v_current.predecessor_digest, 'hex'), repeat('0', 64)),
            v_current.issued_at, v_current.issuer_identity), 'UTF8'))
        AND NOT EXISTS (SELECT FROM game_character_restore_notices n
                         WHERE n.recovery_generation = v_current.recovery_generation
                           AND NOT n.platform_recorded)
    ) IS NOT TRUE THEN
        RETURN FALSE;
    END IF;
    INSERT INTO game_character_recovery_admissions(authority_scope_id, recovery_generation,
        recovery_event_id, predecessor_generation, predecessor_digest, issued_at, issuer_identity,
        reconciled_at)
    VALUES (p_authority_scope_id, v_current.recovery_generation + 1, p_recovery_event_id,
        v_current.recovery_generation, p_predecessor_digest, p_issued_at, p_issuer_identity,
        floor(extract(epoch FROM statement_timestamp()) * 1000)::BIGINT);
    INSERT INTO game_character_restore_notices(recovery_generation, notice)
    VALUES (v_current.recovery_generation + 1, p_notice);
    RETURN TRUE;
END; $$;
REVOKE ALL ON FUNCTION game_character_admit_successor_recovery(
    TEXT, UUID, NUMERIC, BYTEA, NUMERIC, TEXT, TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_character_admit_successor_recovery(
    TEXT, UUID, NUMERIC, BYTEA, NUMERIC, TEXT, TEXT) TO oteryn_game_control;

-- `--node-config`: publish the retained Store and Prey Store decisions while
-- Platform reconciles. A surviving Prey receipt is attested again in the new
-- generation and then marked as published. The immutable trigger still refuses
-- every other change, and the control role writes no operation and no grant.
GRANT SELECT (transaction_id, placement_recovery_generation)
    ON game_hireling_lamp_transitions TO oteryn_game_control;
GRANT SELECT (claim_id, kind, account_id, world_id, credited)
    ON game_account_prey_wildcard_entries TO oteryn_game_control;
GRANT INSERT (operation_id, recovery_generation, receipt, decision_digest),
    UPDATE (published_in_generation) ON game_store_prey_receipts TO oteryn_game_control;
