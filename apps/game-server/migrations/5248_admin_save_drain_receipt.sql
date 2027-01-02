-- world.save_now returns the ADM-03 host drain receipt that migration 5200 issues. The receipt
-- covers the save's own node receipt, so the digest has to be known before that is stored: this
-- function tells it, and the node issues the receipt in the same transaction and compares.
CREATE INDEX admin_node_receipts_sealed_drain ON public.admin_node_receipts (operation_id)
    WHERE receipt #>> '{result,operation}' = 'node.drain'
      AND receipt #>> '{result,result,gameplay_sealed}' = 'true';

-- The receipt of the drain that sealed the present closing of the World: the one that is recorded
-- already, else the one that this save would give. NULL while the World is not drained by the node
-- that holds the Channel. No relation of the live game is locked before the World is known to be
-- closed and empty.
CREATE FUNCTION public.game_admin_plan_host_drain_receipt(
    p_world uuid, p_channel uuid, p_save_operation uuid, p_saved_revision uuid
) RETURNS TABLE (receipt_digest text, drain_operation text, recorded boolean)
LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    v_admission uuid;
    v_node uuid;
    v_registration numeric(20, 0);
    v_generation numeric(20, 0);
    v_drain uuid;
    v_known text;
BEGIN
    SELECT a.revision INTO v_admission FROM public.admin_world_admission AS a
     WHERE a.world_id = p_world AND a.state IN ('closed', 'maintenance');
    IF NOT FOUND
       OR EXISTS (SELECT 1 FROM public.game_durability_reconnect_sessions AS live
                   WHERE live.world_id = p_world AND live.session_state <> 3)
       OR public.game_lock_world_drain_population_v1(p_world, v_admission) <> 'empty' THEN
        RETURN;
    END IF;
    SELECT s.holder_node_id, s.holder_registration_revision, s.ownership_generation
      INTO v_node, v_registration, v_generation
      FROM public.game_runtime_scope_assignments AS s
     WHERE s.scope_key = '\x01'::bytea || uuid_send(p_world) || uuid_send(p_channel) AND s.state = 1
       FOR SHARE OF s;
    IF NOT FOUND THEN
        RETURN;
    END IF;
    SELECT r.receipt_digest INTO v_known FROM public.admin_host_drain_receipts AS r
     WHERE r.world_id = p_world AND r.channel_id = p_channel AND r.node_id = v_node
       AND r.registration_revision = v_registration AND r.ownership_generation = v_generation
       AND r.admission_revision = v_admission
     ORDER BY r.recorded_at DESC LIMIT 1;
    IF v_known IS NOT NULL THEN
        RETURN QUERY SELECT v_known, NULL::text, true;
        RETURN;
    END IF;
    SELECT drained.operation_id INTO v_drain
      FROM public.admin_node_receipts AS drained
      JOIN public.admin_effect_attempts AS drain
        ON drain.operation_id = drained.operation_id AND drain.request_id = drained.request_id
     WHERE drained.receipt #>> '{result,operation}' = 'node.drain'
       AND drained.receipt #>> '{result,result,gameplay_sealed}' = 'true'
       AND drained.receipt #>> '{result,result,admission_closed}' = 'true'
       AND drained.receipt #>> '{result,result,sessions_remaining}' = '0'
       AND drain.state = 'committed' AND drain.envelope ->> 'operation' = 'node.drain'
       AND drain.envelope ->> 'dry_run' = 'false'
       AND drain.envelope #>> '{target,world_id}' = p_world::text
       AND drain.envelope #>> '{target,node_id}' = v_node::text
       -- One drain has one receipt. After the Channel moved to a new assignment the World needs
       -- another drain, and until then a save has no receipt to give.
       AND NOT EXISTS (SELECT 1 FROM public.admin_host_drain_receipts AS used
                        WHERE used.drain_operation_id = drained.operation_id)
       AND uuid_extract_timestamp(v_admission) <= (drained.receipt ->> 'completed_at')::timestamptz
     ORDER BY (drained.receipt ->> 'completed_at')::timestamptz DESC LIMIT 1;
    IF v_drain IS NULL THEN
        RETURN;
    END IF;
    -- The same document as in game_admin_issue_host_drain_receipt. The caller compares the two.
    RETURN QUERY SELECT encode(sha256(convert_to(jsonb_build_object(
        'contract', 'oteryn.admin-host-drain-receipt.v1',
        'world_id', p_world, 'channel_id', p_channel, 'node_id', v_node,
        'registration_revision', v_registration::text, 'ownership_generation', v_generation::text,
        'admission_revision', v_admission, 'drain_operation_id', v_drain,
        'save_operation_id', p_save_operation, 'saved_revision', p_saved_revision
    )::text, 'UTF8')), 'hex'), v_drain::text, false;
END;
$$;
REVOKE ALL ON FUNCTION public.game_admin_plan_host_drain_receipt(uuid, uuid, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_admin_plan_host_drain_receipt(uuid, uuid, uuid, uuid)
    TO oteryn_game_runtime;
