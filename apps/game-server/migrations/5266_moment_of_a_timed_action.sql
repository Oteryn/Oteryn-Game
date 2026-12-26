-- The moment of an action that the player was answered before its save (channel memory save
-- design 8.4). A worn item runs out from the moment it was put on, and the save of that move may
-- come seconds later. The saver gives the moment. A move without one is as old as its commit, as
-- before: that is what the ordinary transaction and a node of an older binary write. A torch has
-- the same with a function of its own, and game_torch_use stays as it is.
ALTER TABLE game_character_equipment_receipts
    ADD COLUMN IF NOT EXISTS moved_at_unix_ms BIGINT;

CREATE INDEX IF NOT EXISTS game_character_equipment_receipt_moments
    ON game_character_equipment_receipts (character_id, moved_at_unix_ms)
    WHERE moved_at_unix_ms IS NOT NULL;

-- A moment lies in the last day. The saver keeps what the players were answered until the database
-- is back, however long that takes, so the bound is far beyond any outage: a refused move takes
-- everything with it that came after it. Nothing goes behind what is recorded already.
CREATE OR REPLACE FUNCTION game_action_moment_allowed(p_moment_ms BIGINT, p_last_ms BIGINT)
RETURNS BOOLEAN LANGUAGE sql VOLATILE AS $$
    SELECT p_moment_ms <= now_ms AND p_moment_ms >= now_ms - 86400000
       AND p_moment_ms >= COALESCE(p_last_ms, p_moment_ms)
      FROM (SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint AS now_ms) clock
$$;

-- The caller has locked the root of the Character, so no other move of its gear comes between.
CREATE OR REPLACE FUNCTION game_equipment_moment_guard()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF NOT game_action_moment_allowed(NEW.moved_at_unix_ms, (
        SELECT max(r.moved_at_unix_ms) FROM game_character_equipment_receipts r
         WHERE r.character_id = NEW.character_id AND r.moved_at_unix_ms IS NOT NULL
    )) THEN
        RAISE EXCEPTION 'the moment of this equipment move is not allowed' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;

DROP TRIGGER IF EXISTS game_equipment_moment_allowed ON game_character_equipment_receipts;
CREATE TRIGGER game_equipment_moment_allowed
    BEFORE INSERT ON game_character_equipment_receipts
    FOR EACH ROW WHEN (NEW.moved_at_unix_ms IS NOT NULL)
    EXECUTE FUNCTION game_equipment_moment_guard();

-- USE of a torch in the main backpack that the player was answered at p_moment_ms. The saver has
-- proven and locked the session and the root of the Character. The torch burns from that moment,
-- or keeps what it had left at that moment, with the durations and the receipt of game_torch_use.
-- 1: done, or done before by the same transaction. 2: not the torch that memory saw. 4: over.
CREATE OR REPLACE FUNCTION game_torch_use_at(
    p_item UUID, p_session UUID, p_command NUMERIC, p_intent BYTEA, p_generation NUMERIC,
    p_connection NUMERIC, p_transaction UUID, p_key TEXT, p_moment_ms BIGINT
) RETURNS SMALLINT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    r game_torch_transitions%ROWTYPE;
    i game_item_instances%ROWTYPE;
    c game_torch_clocks%ROWTYPE;
    s game_durability_reconnect_sessions%ROWTYPE;
    k RECORD;
    stage RECORD;
BEGIN
    IF p_transaction IS NULL OR p_moment_ms IS NULL OR p_intent IS NULL
        OR octet_length(p_intent) NOT BETWEEN 1 AND 529
        OR p_command IS NULL OR p_command NOT BETWEEN 1 AND 18446744073709551615
    THEN RETURN 2; END IF;
    SELECT * INTO r FROM game_torch_transitions h
     WHERE h.transaction_id = p_transaction
        OR h.game_session_id = p_session AND h.command_id = p_command;
    IF FOUND THEN
        RETURN CASE WHEN r.transaction_id = p_transaction AND r.game_session_id = p_session
                     AND r.command_id = p_command AND r.item_instance_id = p_item
                     AND r.intent = p_intent THEN 1 ELSE 2 END;
    END IF;
    SELECT * INTO s FROM game_durability_reconnect_sessions s0 WHERE s0.game_session_id = p_session;
    IF NOT FOUND THEN RETURN 2; END IF;
    SELECT * INTO i FROM game_item_instances i0
     WHERE i0.item_instance_id = p_item AND i0.definition_family = 'Item'
       AND i0.definition_revision_ref = 'definition-r1' AND i0.definition_production_key = p_key
       AND i0.lifecycle = 1 AND i0.quantity = 1
       FOR UPDATE;
    IF NOT FOUND
        OR s.session_state NOT IN (1, 2) OR s.runtime_scope_kind <> 1
        OR i.world_id IS DISTINCT FROM s.runtime_scope_world_id
        OR s.scope_ownership_generation IS DISTINCT FROM p_generation
        OR s.current_generation IS DISTINCT FROM p_connection
        OR NOT EXISTS (SELECT 1 FROM game_durability_admission_character_guards g
            WHERE g.character_id = s.character_id AND g.eligible
              AND g.holder_game_session_id = p_session
              AND g.lease_generation = s.character_lease_generation)
        OR NOT EXISTS (SELECT 1 FROM game_runtime_scope_assignments a
            WHERE a.world_id = i.world_id AND a.channel_id = s.runtime_scope_channel_id
              AND a.state = 1 AND a.ownership_generation = p_generation)
    THEN RETURN 2; END IF;
    SELECT * INTO k FROM game_torch_custody(p_item);
    IF NOT FOUND OR k.kind <> 2 OR k.character_id IS DISTINCT FROM s.character_id
    THEN RETURN 2; END IF;
    SELECT * INTO stage FROM game_torch_stage(p_key);
    IF NOT FOUND THEN RETURN 2; END IF;
    SELECT * INTO c FROM game_torch_clocks t WHERE t.item_instance_id = p_item;
    IF stage.id = 2926 OR c.deadline_ms <= p_moment_ms THEN RETURN 4; END IF;
    IF NOT game_action_moment_allowed(p_moment_ms, (
        SELECT max(h.occurred_at_ms) FROM game_torch_transitions h WHERE h.item_instance_id = p_item
    )) THEN
        RAISE EXCEPTION 'the moment of this torch use is not allowed' USING ERRCODE = '23514';
    END IF;
    r.transaction_id := p_transaction;
    r.item_instance_id := p_item;
    r.game_session_id := p_session;
    r.command_id := p_command;
    r.intent := p_intent;
    r.before_item := to_jsonb(i);
    r.before_location := k.location;
    r.custody_kind := k.kind;
    r.deadline_before_ms := c.deadline_ms;
    r.occurred_at_ms := p_moment_ms;
    r.created_xact_id := pg_current_xact_id();
    IF mod(stage.id, 2) = 0 THEN
        r.target_key := 'oteryn:item.tibia.i' || (stage.id + 1);
        r.deadline_after_ms := p_moment_ms + coalesce(c.remaining_ms, stage.duration_ms);
    ELSE
        r.target_key := 'oteryn:item.tibia.i' || (stage.id - 1);
        r.remaining_after_ms := coalesce(c.deadline_ms - p_moment_ms, stage.duration_ms);
    END IF;
    PERFORM game_torch_apply(r);
    RETURN 1;
END
$$;

DO $$
DECLARE
    proc TEXT;
BEGIN
    FOREACH proc IN ARRAY ARRAY[
        'game_action_moment_allowed(BIGINT, BIGINT)', 'game_equipment_moment_guard()',
        'game_torch_use_at(UUID, UUID, NUMERIC, BYTEA, NUMERIC, NUMERIC, UUID, TEXT, BIGINT)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp', proc, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', proc);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime', proc);
    END LOOP;
END $$;
