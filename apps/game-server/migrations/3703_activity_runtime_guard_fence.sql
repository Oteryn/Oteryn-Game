-- The assignment writer can fence readiness only for the assignment whose
-- grant-checked decision and receipt it just wrote in this transaction.
CREATE OR REPLACE FUNCTION game_admin_fence_runtime_guard(p_scope bytea,p_change text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    previous game_durability_admission_runtime_guards;
    decided game_runtime_scope_assignment_receipts;
    guard_scope bytea;
    key_bytes bytea;
    original bytea;
    prefix bytea;
    offset_precondition integer;
    offset_state integer;
    observed bigint;
    payload text;
BEGIN
    SELECT r.* INTO decided FROM game_runtime_scope_assignment_receipts r
    JOIN game_runtime_scope_assignments a USING(scope_key,source_revision,ownership_generation)
    WHERE r.scope_key=p_scope AND r.xmin=pg_current_xact_id()::xid;
    IF NOT FOUND THEN RETURN false; END IF;
    -- Activity assignments use tag 3; Runtime Instance guards use tag 2.
    guard_scope := CASE get_byte(p_scope,0) WHEN 3 THEN set_byte(p_scope,0,2) ELSE p_scope END;
    key_bytes := decode('03','hex') || guard_scope;
    SELECT * INTO previous FROM game_durability_admission_runtime_guards g WHERE g.scope_key=guard_scope FOR UPDATE;
    IF NOT FOUND OR previous.ownership_generation>decided.ownership_generation
        OR decided.fenced_publication_revision IS DISTINCT FROM previous.publication_revision+1
    THEN RETURN false; END IF;
    original := game_admin_offline_wire_payload(previous.change_json);
    prefix := key_bytes || game_admin_offline_wire_text(previous.source_authority) || decode('03','hex')
        || game_admin_offline_wire_u64(previous.source_revision)
        || game_admin_offline_wire_text(previous.decision_identity)
        || int8send(previous.source_observed_at) || game_admin_offline_wire_u64(previous.clock_uncertainty_seconds);
    IF substring(original FOR length(prefix)) IS DISTINCT FROM prefix THEN RETURN false; END IF;
    offset_precondition := length(prefix);
    offset_state := offset_precondition + CASE get_byte(original,offset_precondition)
        WHEN 1 THEN CASE get_byte(original,offset_precondition+1) WHEN 0 THEN 2 WHEN 1 THEN 10 END
        WHEN 2 THEN 9 END + 8;
    IF offset_state IS NULL OR substring(original FROM offset_state+1 FOR 10)
        IS DISTINCT FROM decode('03','hex') || game_admin_offline_wire_u64(previous.ownership_generation)
                         || boolsend(previous.ready) THEN RETURN false; END IF;
    observed := greatest(decided.decided_at,previous.source_observed_at);
    payload := game_admin_offline_wire_envelope(key_bytes ||
        game_admin_offline_wire_text(previous.source_authority) || decode('03','hex')
        || game_admin_offline_wire_u64(previous.source_revision+1)
        || game_admin_offline_wire_text(decided.decision_identity)
        || int8send(observed) || int8send(0) || decode('02','hex')
        || game_admin_offline_wire_u64(previous.publication_revision)
        || game_admin_offline_wire_u64(decided.fenced_publication_revision)
        || decode('03','hex') || game_admin_offline_wire_u64(decided.ownership_generation)
        || decode('00','hex') || substring(original FROM offset_state+11));
    IF p_change IS DISTINCT FROM payload THEN RETURN false; END IF;
    UPDATE game_durability_admission_runtime_guards SET ownership_generation=decided.ownership_generation,
        ready=false,publication_revision=decided.fenced_publication_revision,
        source_revision=previous.source_revision+1,decision_identity=decided.decision_identity,
        source_observed_at=observed,clock_uncertainty_seconds=0,change_json=payload
    WHERE scope_key=guard_scope;
    INSERT INTO game_durability_admission_guard_history
        (guard_key,publication_revision,source_authority,source_revision,decision_identity,change_json)
    VALUES(key_bytes,decided.fenced_publication_revision,previous.source_authority,previous.source_revision+1,
           decided.decision_identity,payload);
    RETURN true;
END;
$$;
REVOKE ALL ON FUNCTION game_admin_fence_runtime_guard(bytea,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_fence_runtime_guard(bytea,text) TO oteryn_game_control;
