-- One item between an opened container on the Ground and the containers of the Character, both
-- ways. The Ground equivalent of the named-House proof (1169): the receipt names each Ground root,
-- and the root is locked, current, of this scope and in reach of the Character.
CREATE TABLE game_ground_container_loop_proofs (
    transaction_id UUID PRIMARY KEY REFERENCES game_item_loop_move_receipts(transaction_id)
        DEFERRABLE INITIALLY DEFERRED,
    source_root UUID REFERENCES game_item_instances(item_instance_id),
    destination_root UUID REFERENCES game_item_instances(item_instance_id),
    actor_position BYTEA NOT NULL CHECK (octet_length(actor_position) = 10),
    created_xact_id XID8 NOT NULL,
    CHECK (source_root IS NOT NULL OR destination_root IS NOT NULL)
);
REVOKE ALL ON game_ground_container_loop_proofs FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT SELECT ON game_ground_container_loop_proofs TO oteryn_game_runtime, oteryn_game_control;

-- The Ground root over a live item and how many containers lie between them (0: the root itself).
CREATE FUNCTION game_ground_container_root(p_item UUID)
RETURNS TABLE(root UUID, depth INT) LANGUAGE sql STABLE SECURITY DEFINER AS $$
    WITH RECURSIVE path(item, hops, seen, cycle) AS (
        SELECT p_item, 0, ARRAY[p_item], false
        UNION ALL
        SELECT n.parent_item_instance_id, p.hops + 1, p.seen || n.parent_item_instance_id,
               n.parent_item_instance_id = ANY(p.seen)
          FROM path p JOIN game_item_nested_entries n ON n.item_instance_id = p.item
         WHERE p.hops < 9 AND NOT p.cycle
    )
    SELECT g.item_instance_id, p.hops
      FROM path p JOIN game_item_ground_locations g ON g.item_instance_id = p.item
     WHERE p.hops <= 8 AND NOT p.cycle
       AND NOT EXISTS (SELECT 1 FROM path q
             LEFT JOIN game_item_instances i ON i.item_instance_id = q.item
            WHERE q.cycle OR q.hops > 8 OR i.world_id IS DISTINCT FROM g.world_id
               OR (q.hops > 0 AND (i.lifecycle, i.quantity) IS DISTINCT FROM (1::smallint, 1::bigint)))
       AND NOT EXISTS (SELECT 1 FROM game_item_nested_entries n
            WHERE n.item_instance_id = g.item_instance_id)
     LIMIT 1
$$;

CREATE FUNCTION game_ground_container_reachable(p_position BYTEA, p_actor BYTEA)
RETURNS BOOLEAN LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE a BIGINT[] := '{}'; b BIGINT[] := '{}'; v BIGINT; off INTEGER;
BEGIN
    IF octet_length(p_position) IS DISTINCT FROM 10 OR octet_length(p_actor) IS DISTINCT FROM 10 THEN
        RETURN FALSE;
    END IF;
    FOREACH off IN ARRAY ARRAY[0,4] LOOP
        v := (get_byte(p_position,off)::bigint<<24) + (get_byte(p_position,off+1)::bigint<<16)
           + (get_byte(p_position,off+2)::bigint<<8) + get_byte(p_position,off+3);
        a := array_append(a, CASE WHEN v >= 2147483648 THEN v - 4294967296 ELSE v END);
        v := (get_byte(p_actor,off)::bigint<<24) + (get_byte(p_actor,off+1)::bigint<<16)
           + (get_byte(p_actor,off+2)::bigint<<8) + get_byte(p_actor,off+3);
        b := array_append(b, CASE WHEN v >= 2147483648 THEN v - 4294967296 ELSE v END);
    END LOOP;
    RETURN substring(p_position FROM 9 FOR 2) = substring(p_actor FROM 9 FOR 2)
       AND abs(a[1] - b[1]) <= 1 AND abs(a[2] - b[2]) <= 1;
END $$;

CREATE FUNCTION game_ground_container_loop_prepare(p_transaction UUID, p_source UUID,
    p_destination UUID, p_actor BYTEA)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    r game_item_loop_move_receipts%ROWTYPE;
    g game_item_ground_locations%ROWTYPE;
    i game_item_instances%ROWTYPE;
    v_root UUID;
BEGIN
    SELECT * INTO r FROM game_item_loop_move_receipts
     WHERE transaction_id = p_transaction AND created_xact_id = pg_current_xact_id();
    IF NOT FOUND OR (p_source IS NULL AND p_destination IS NULL) THEN
        RAISE EXCEPTION 'Ground container move requires its current receipt' USING ERRCODE = '23514';
    END IF;
    -- The Item row first, as a pickup of the container locks it.
    FOR v_root IN SELECT DISTINCT x FROM unnest(ARRAY[p_source, p_destination]) x
                   WHERE x IS NOT NULL ORDER BY x LOOP
        SELECT * INTO i FROM game_item_instances WHERE item_instance_id = v_root FOR UPDATE;
        SELECT * INTO g FROM game_item_ground_locations WHERE item_instance_id = v_root FOR UPDATE;
        IF i.item_instance_id IS NULL OR g.item_instance_id IS NULL
           OR i.lifecycle <> 1 OR i.quantity <> 1 OR i.world_id <> r.world_id OR g.world_id <> r.world_id
           OR (g.scope_kind, g.channel_id, g.instance_id)
              IS DISTINCT FROM (r.scope_kind, r.channel_id, r.instance_id)
           OR g.runtime_scope_ownership_generation <> r.scope_generation
           -- A corpse keeps its own loot rights.
           OR EXISTS (SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id = v_root
                AND m.loot_purpose_key = 'CORPSE_MATERIALIZATION')
           OR NOT (game_item_loop_drop_ref(g.corpse_ref)
                   OR game_monster_item_push_ground_current(v_root)
                   OR game_item_loop_map_mint_source(v_root)
                   OR game_item_action_ground_source(v_root)
                   OR game_item_map_harvest_source(v_root)
                   OR game_item_quest_floor_reward_source(v_root))
           OR NOT game_ground_container_reachable(g.spatial_position, p_actor) THEN
            RAISE EXCEPTION 'Ground container root is not current and reachable' USING ERRCODE = '23514';
        END IF;
    END LOOP;
    INSERT INTO game_ground_container_loop_proofs
        VALUES (p_transaction, p_source, p_destination, p_actor, pg_current_xact_id());
END $$;

-- The depth of an item under a Ground root that this receipt proved, else no row.
CREATE FUNCTION game_ground_container_held(p_transaction UUID, p_item UUID)
RETURNS TABLE(root UUID, depth INT) LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT b.root, b.depth FROM game_ground_container_loop_proofs p
      CROSS JOIN LATERAL game_ground_container_root(p_item) b
     WHERE p.transaction_id = p_transaction AND p.created_xact_id = pg_current_xact_id()
       AND b.root IN (p.source_root, p.destination_root)
$$;

DO $$
DECLARE f REGPROCEDURE;
BEGIN
    FOREACH f IN ARRAY ARRAY[
        'game_ground_container_root(UUID)'::regprocedure,
        'game_ground_container_reachable(BYTEA,BYTEA)'::regprocedure,
        'game_ground_container_loop_prepare(UUID,UUID,UUID,BYTEA)'::regprocedure,
        'game_ground_container_held(UUID,UUID)'::regprocedure
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp', f, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC,oteryn_game_runtime,oteryn_game_control', f);
    END LOOP;
END $$;
GRANT EXECUTE ON FUNCTION game_ground_container_root(UUID),
    game_ground_container_loop_prepare(UUID,UUID,UUID,BYTEA) TO oteryn_game_runtime;

DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    old := $old$    IF NEW.from_kind = 7 THEN$old$;
    new := $new$    IF NEW.from_kind IN (7,9) AND EXISTS (
        SELECT 1 FROM game_ground_container_held(NEW.transaction_id, NEW.item_instance_id) h
         WHERE h.depth >= 1) THEN
        RETURN NEW;
    END IF;
$new$ || old;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'item loop line admission has an unknown body';
    END IF;
    EXECUTE replace(body,old,new);

    body := pg_get_functiondef('game_item_loop_line_proven()'::regprocedure);
    -- A container may be the Ground root itself. It counts as one level, as it will when the root
    -- is picked up, so no Ground tree grows past what a Character can carry.
    old := $old$          FROM game_item_loop_owner(NEW.to_parent_item_instance_id) o;$old$;
    new := old || $new$
        IF v_owner IS NULL THEN
            SELECT r.character_id, h.depth + 1 INTO v_owner, v_depth
              FROM game_ground_container_held(NEW.transaction_id, NEW.to_parent_item_instance_id) h
             CROSS JOIN LATERAL game_item_loop_subtree(h.root) t
             WHERE t.height <= 7 AND t.size <= 500 AND NEW.to_capacity <> 0
               AND NOT EXISTS (SELECT 1 FROM game_item_container_entries x
                    WHERE x.parent_item_instance_id = NEW.to_parent_item_instance_id)
               AND NOT EXISTS (SELECT 1 FROM game_item_corpse_container_entries x
                    WHERE x.parent_item_instance_id = NEW.to_parent_item_instance_id);
        END IF;$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'item loop line proof has an unknown destination';
    END IF;
    body := replace(body,old,new);
    old := $old$FROM game_item_loop_owner(NEW.item_instance_id) o;$old$;
    new := old || $new$
        IF v_owner IS NULL THEN
            SELECT r.character_id, h.depth INTO v_owner, v_depth
              FROM game_ground_container_held(NEW.transaction_id, NEW.item_instance_id) h;
        END IF;$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'item loop line proof has an unknown unchanged line';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
