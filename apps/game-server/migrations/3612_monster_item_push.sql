-- A successful monster push transfers Ground custody, optionally merging a
-- conserved quantity into the destination stack. A failed push has no receipt.
CREATE TABLE game_monster_item_push_receipts (
    transaction_id uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(transaction_id)),
    item_instance_id uuid NOT NULL REFERENCES game_item_instances(item_instance_id),
    actor_placement bytea NOT NULL CHECK (octet_length(actor_placement) = 16),
    position_revision numeric(20,0) NOT NULL CHECK (position_revision >= 0),
    step_due_us numeric(20,0) NOT NULL CHECK (step_due_us >= 0),
    holder_node_id uuid NOT NULL,
    holder_registration_revision numeric(20,0) NOT NULL,
    before_item jsonb NOT NULL,
    before_ground jsonb NOT NULL,
    destination bytea NOT NULL CHECK (octet_length(destination) = 10),
    receiver_id uuid REFERENCES game_item_instances(item_instance_id),
    before_receiver jsonb,
    before_receiver_ground jsonb,
    merge_quantity bigint NOT NULL CHECK (merge_quantity >= 0),
    stack_maximum integer,
    blocks_movement boolean NOT NULL,
    blocks_projectile boolean NOT NULL,
    immovable_block_solid boolean NOT NULL CHECK (NOT immovable_block_solid),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE (actor_placement, position_revision, step_due_us, item_instance_id),
    CHECK ((receiver_id IS NULL AND before_receiver IS NULL AND before_receiver_ground IS NULL
            AND stack_maximum IS NULL AND merge_quantity = 0)
        OR (receiver_id IS NOT NULL AND receiver_id <> item_instance_id AND before_receiver IS NOT NULL
            AND before_receiver_ground IS NOT NULL AND stack_maximum IS NOT NULL AND merge_quantity > 0))
);
CREATE INDEX game_monster_item_push_by_item ON game_monster_item_push_receipts(item_instance_id);
CREATE INDEX game_monster_item_push_by_receiver ON game_monster_item_push_receipts(receiver_id);
REVOKE ALL ON game_monster_item_push_receipts FROM PUBLIC;
GRANT SELECT ON game_monster_item_push_receipts TO oteryn_game_runtime, oteryn_game_control;

CREATE FUNCTION game_monster_item_push_scope_current(
    g game_item_ground_locations, node uuid, registration numeric
) RETURNS boolean LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    suffix bytea := uuid_send(g.world_id) || uuid_send(COALESCE(g.channel_id, g.instance_id));
BEGIN
    IF NOT game_runtime_scope_assignment_history_valid() THEN RETURN false; END IF;
    PERFORM 1
      FROM game_runtime_scope_assignments a
      JOIN game_durability_admission_runtime_guards guard
        ON guard.scope_key = CASE g.scope_kind WHEN 1 THEN '\x01'::bytea ELSE '\x02'::bytea END || suffix
     WHERE a.scope_key = CASE g.scope_kind WHEN 1 THEN '\x01'::bytea ELSE '\x03'::bytea END || suffix
       AND a.scope_kind = CASE g.scope_kind WHEN 1 THEN 1 ELSE 3 END
       AND a.world_id = g.world_id AND a.channel_id IS NOT DISTINCT FROM g.channel_id
       AND a.activity_instance_id IS NOT DISTINCT FROM g.instance_id AND a.house_key IS NULL
       AND a.state = 1 AND guard.ready AND guard.ownership_generation = a.ownership_generation
       AND a.ownership_generation = g.runtime_scope_ownership_generation
       AND a.holder_node_id = node AND a.holder_registration_revision = registration
       FOR SHARE OF a, guard;
    RETURN FOUND AND game_node_lock_current_registration(node, registration);
END $$;

CREATE FUNCTION game_monster_item_push_attributes(p_item uuid) RETURNS jsonb
LANGUAGE sql STABLE AS $$
    SELECT COALESCE((
        SELECT m.source_attributes FROM game_native_map_item_receipts m
        JOIN game_item_instances i ON i.minted_transaction_id = m.transaction_id
        WHERE i.item_instance_id = p_item AND m.item_instance_id = p_item
    ), '{}'::jsonb)
$$;

CREATE FUNCTION game_monster_item_push_movable(p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT NOT (attrs ? '5') AND (attrs -> '4') IS DISTINCT FROM '100'::jsonb
    FROM game_monster_item_push_attributes(p_item) AS source(attrs)
$$;

CREATE FUNCTION game_monster_item_push_admit() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    i game_item_instances%ROWTYPE;
    g game_item_ground_locations%ROWTYPE;
BEGIN
    SELECT * INTO STRICT g FROM game_item_ground_locations WHERE item_instance_id = NEW.item_instance_id;
    IF NOT game_monster_item_push_scope_current(g, NEW.holder_node_id, NEW.holder_registration_revision) THEN
        RAISE EXCEPTION 'monster push requires current scope assignment and incarnation' USING ERRCODE = '23514';
    END IF;
    SELECT * INTO STRICT i FROM game_item_instances WHERE item_instance_id = NEW.item_instance_id FOR UPDATE;
    IF NEW.created_xact_id <> pg_current_xact_id() OR i.lifecycle <> 1
       OR to_jsonb(i) IS DISTINCT FROM NEW.before_item OR to_jsonb(g) IS DISTINCT FROM NEW.before_ground
       OR NOT game_monster_item_push_movable(NEW.item_instance_id)
       OR octet_length(g.spatial_position) <> 10 OR NEW.immovable_block_solid
       OR substring(NEW.destination from 9) <> substring(g.spatial_position from 9)
       OR abs(('x'||encode(substring(NEW.destination from 1 for 4),'hex'))::bit(32)::int::bigint
            - ('x'||encode(substring(g.spatial_position from 1 for 4),'hex'))::bit(32)::int::bigint)
        + abs(('x'||encode(substring(NEW.destination from 5 for 4),'hex'))::bit(32)::int::bigint
            - ('x'||encode(substring(g.spatial_position from 5 for 4),'hex'))::bit(32)::int::bigint) <> 1
       THEN
        RAISE EXCEPTION 'monster push requires unchanged adjacent Ground custody' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END $$;

-- The runtime can only create a receipt via this owner-authenticated writer.
-- The incarnation secret is a bound input and is never stored in the receipt.
CREATE FUNCTION game_monster_item_push_open(
    p_scope bytea, p_node uuid, p_registration numeric, p_secret bytea,
    p_actor bytea, p_revision numeric, p_due numeric,
    p_item uuid, p_item_revision numeric, p_ordinal bigint,
    p_cells bytea[], p_maps text[], p_destination_xy bytea,
    p_receiver uuid, p_receiver_revision numeric, p_maximum integer, p_flags boolean[]
) RETURNS SETOF game_monster_item_push_receipts
LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
DECLARE
    i game_item_instances%ROWTYPE;
    g game_item_ground_locations%ROWTYPE;
    receiver game_item_instances%ROWTYPE;
    receiver_ground game_item_ground_locations%ROWTYPE;
    dest bytea;
    merged bigint := 0;
BEGIN
    SELECT * INTO g FROM game_item_ground_locations WHERE item_instance_id = p_item;
    IF NOT FOUND OR p_scope IS DISTINCT FROM
            (CASE g.scope_kind WHEN 1 THEN '\x01'::bytea ELSE '\x03'::bytea END
             || uuid_send(g.world_id) || uuid_send(COALESCE(g.channel_id, g.instance_id)))
       OR NOT game_monster_item_push_scope_current(g, p_node, p_registration)
       OR game_node_prove_current_incarnation(p_node, p_registration, p_secret) IS DISTINCT FROM true THEN
        RAISE EXCEPTION 'monster push requires current scope assignment and incarnation' USING ERRCODE = '23514';
    END IF;
    IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
               WHERE r.actor_placement = p_actor AND r.position_revision = p_revision
                 AND r.step_due_us = p_due AND r.created_xact_id <> pg_current_xact_id()) THEN
        RAISE EXCEPTION 'monster push step already committed' USING ERRCODE = '23514';
    END IF;
    SELECT * INTO i FROM game_item_instances WHERE item_instance_id = p_item FOR UPDATE;
    IF NOT FOUND OR i.state_revision IS DISTINCT FROM p_item_revision OR i.lifecycle <> 1
       OR g.stack_ordinal IS DISTINCT FROM p_ordinal
       OR NOT EXISTS (SELECT 1 FROM unnest(p_cells, p_maps) target(cell, map)
                       WHERE (target.cell,target.map) = (g.spatial_position,g.map_revision)) THEN
        RAISE EXCEPTION 'monster push source changed' USING ERRCODE = '23514';
    END IF;
    dest := p_destination_xy || substring(g.spatial_position from 9);
    IF p_receiver IS NOT NULL THEN
        SELECT * INTO STRICT receiver FROM game_item_instances WHERE item_instance_id = p_receiver FOR UPDATE;
        SELECT * INTO STRICT receiver_ground FROM game_item_ground_locations WHERE item_instance_id = p_receiver;
        IF receiver.lifecycle <> 1 OR receiver.state_revision IS DISTINCT FROM p_receiver_revision
           OR receiver_ground.world_id <> g.world_id OR receiver_ground.scope_kind <> g.scope_kind
           OR receiver_ground.channel_id IS DISTINCT FROM g.channel_id
           OR receiver_ground.instance_id IS DISTINCT FROM g.instance_id
           OR receiver_ground.runtime_scope_ownership_generation <> g.runtime_scope_ownership_generation
           OR receiver_ground.spatial_position <> dest OR receiver_ground.map_revision <> g.map_revision
           OR (receiver.definition_family,receiver.definition_production_key,receiver.definition_revision_ref)
               IS DISTINCT FROM (i.definition_family,i.definition_production_key,i.definition_revision_ref)
           OR NOT game_monster_item_push_movable(p_receiver)
           OR (game_monster_item_push_attributes(p_receiver) - '15')
               IS DISTINCT FROM (game_monster_item_push_attributes(p_item) - '15')
           OR p_maximum IS NULL OR p_maximum NOT BETWEEN 2 AND 65535
           OR i.quantity > p_maximum OR receiver.quantity >= p_maximum
           OR EXISTS (SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id IN (p_item,p_receiver))
           OR EXISTS (SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id IN (p_item,p_receiver))
           THEN
            RAISE EXCEPTION 'monster push requires matching destination stack' USING ERRCODE = '23514';
        END IF;
        merged := LEAST(i.quantity, p_maximum - receiver.quantity);
    END IF;
    RETURN QUERY INSERT INTO game_monster_item_push_receipts (
        transaction_id,item_instance_id,actor_placement,position_revision,step_due_us,
        holder_node_id,holder_registration_revision,before_item,before_ground,destination,
        receiver_id,before_receiver,before_receiver_ground,merge_quantity,stack_maximum,
        blocks_movement,blocks_projectile,immovable_block_solid
    ) VALUES (
        game_character_uuid_v7(),p_item,p_actor,p_revision,p_due,p_node,p_registration,to_jsonb(i),to_jsonb(g),dest,
        p_receiver,CASE WHEN p_receiver IS NOT NULL THEN to_jsonb(receiver) END,
        CASE WHEN p_receiver IS NOT NULL THEN to_jsonb(receiver_ground) END,merged,p_maximum,
        p_flags[1],p_flags[2],p_flags[3]
    ) RETURNING *;
END $$;

CREATE FUNCTION game_monster_item_push_successor(r game_monster_item_push_receipts, p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT r.created_xact_id = pg_current_xact_id() AND EXISTS (
        SELECT 1 FROM game_item_instances i JOIN game_item_transfer_quantity_evidence e USING(item_instance_id)
        LEFT JOIN game_item_ground_locations g USING(item_instance_id)
        CROSS JOIN LATERAL (
            SELECT CASE WHEN p_item = r.item_instance_id THEN r.before_item ELSE r.before_receiver END AS item,
                   CASE WHEN p_item = r.item_instance_id THEN -r.merge_quantity ELSE r.merge_quantity END AS delta
        ) old
        CROSS JOIN LATERAL (SELECT (old.item->>'quantity')::bigint + old.delta AS quantity) successor
        WHERE p_item IN (r.item_instance_id,r.receiver_id)
          AND i.item_instance_id = p_item AND i.last_transaction_id = r.transaction_id
          AND e.transaction_id = r.transaction_id AND e.quantity_before = (old.item->>'quantity')::bigint
          AND i.state_revision = (old.item->>'state_revision')::numeric + 1
          AND (to_jsonb(i) - ARRAY['state_revision','last_transaction_id','quantity','lifecycle'])
              = (old.item - ARRAY['state_revision','last_transaction_id','quantity','lifecycle'])
          AND i.quantity = successor.quantity
          AND CASE
              WHEN p_item = r.receiver_id THEN i.lifecycle = 1 AND to_jsonb(g) = r.before_receiver_ground
              WHEN successor.quantity = 0 THEN i.lifecycle = 2 AND r.receiver_id IS NOT NULL AND g.item_instance_id IS NULL
              ELSE i.lifecycle = 1 AND g.spatial_position = r.destination
                AND (to_jsonb(g) - ARRAY['spatial_position','stack_ordinal'])
                    = (r.before_ground - ARRAY['spatial_position','stack_ordinal'])
              END
    )
$$;

CREATE FUNCTION game_monster_item_push_proven(r game_monster_item_push_receipts) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT game_monster_item_push_successor(r, r.item_instance_id)
       AND (r.receiver_id IS NULL OR game_monster_item_push_successor(r, r.receiver_id))
$$;

CREATE FUNCTION game_monster_item_push_receipt_proven() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT game_monster_item_push_proven(NEW) THEN
        RAISE EXCEPTION 'monster push requires exact custody and conserved quantity' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END $$;

CREATE FUNCTION game_monster_item_push_ground_current(p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_item_instances i
        JOIN game_item_ground_locations g USING(item_instance_id)
        JOIN game_monster_item_push_receipts r ON r.transaction_id = i.last_transaction_id
          AND i.item_instance_id IN (r.item_instance_id,r.receiver_id)
        CROSS JOIN LATERAL (SELECT CASE WHEN i.item_instance_id = r.item_instance_id
                                       THEN r.before_ground ELSE r.before_receiver_ground END AS ground) old
        WHERE i.item_instance_id = p_item AND i.lifecycle = 1 AND g.spatial_position = r.destination
          AND (to_jsonb(g) - ARRAY['spatial_position','stack_ordinal','runtime_scope_ownership_generation'])
              = (old.ground - ARRAY['spatial_position','stack_ordinal','runtime_scope_ownership_generation'])
          AND (g.runtime_scope_ownership_generation = (old.ground->>'runtime_scope_ownership_generation')::numeric
              OR EXISTS (SELECT 1 FROM game_native_map_scope_adoptions ad
                  WHERE ad.source_transaction_id=i.minted_transaction_id
                    AND ad.ownership_generation=g.runtime_scope_ownership_generation))
    )
$$;

CREATE TRIGGER game_monster_item_push_admit BEFORE INSERT ON game_monster_item_push_receipts
    FOR EACH ROW EXECUTE FUNCTION game_monster_item_push_admit();
CREATE CONSTRAINT TRIGGER game_monster_item_push_receipt_proven AFTER INSERT ON game_monster_item_push_receipts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_monster_item_push_receipt_proven();
CREATE TRIGGER game_monster_item_push_immutable BEFORE UPDATE OR DELETE ON game_monster_item_push_receipts
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_monster_item_push_no_truncate BEFORE TRUNCATE ON game_monster_item_push_receipts
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();

DO $push$
DECLARE edit record; body text; begin_at integer; signature text;
BEGIN
    FOR edit IN SELECT * FROM (VALUES
      ('game_item_instance_change_proven()', $arm$
        IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
            WHERE r.transaction_id = NEW.last_transaction_id AND NEW.item_instance_id IN (r.item_instance_id,r.receiver_id)
              AND game_monster_item_push_proven(r)) THEN RETURN NULL; END IF;
      $arm$),
      ('game_item_ground_removal_proven()', $arm$
        IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
            WHERE r.item_instance_id = OLD.item_instance_id AND r.before_ground = to_jsonb(OLD)
              AND game_monster_item_push_proven(r)) THEN RETURN NULL; END IF;
      $arm$),
      ('game_item_ground_insertion_guard()', $arm$
        IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
            WHERE r.item_instance_id = NEW.item_instance_id AND r.destination = NEW.spatial_position
              AND (to_jsonb(NEW) - ARRAY['spatial_position','stack_ordinal'])
                  = (r.before_ground - ARRAY['spatial_position','stack_ordinal'])
              AND game_monster_item_push_proven(r)) THEN RETURN NULL; END IF;
      $arm$)
    ) AS chain(fn, arm) LOOP
        body := pg_get_functiondef(edit.fn::regprocedure);
        begin_at := regexp_instr(body, '\mBEGIN\M', 1, 1, 0, 'i');
        IF begin_at = 0 THEN RAISE EXCEPTION 'missing monster push guard %', edit.fn; END IF;
        EXECUTE overlay(body placing E'BEGIN\n'||edit.arm from begin_at for 5);
    END LOOP;
    FOREACH signature IN ARRAY ARRAY[
      'game_monster_item_push_open(bytea,uuid,numeric,bytea,bytea,numeric,numeric,uuid,numeric,bigint,bytea[],text[],bytea,uuid,numeric,integer,boolean[])',
      'game_monster_item_push_scope_current(game_item_ground_locations,uuid,numeric)',
      'game_monster_item_push_admit()', 'game_monster_item_push_receipt_proven()',
      'game_monster_item_push_attributes(uuid)', 'game_monster_item_push_movable(uuid)',
      'game_monster_item_push_successor(game_monster_item_push_receipts,uuid)',
      'game_monster_item_push_proven(game_monster_item_push_receipts)', 'game_monster_item_push_ground_current(uuid)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime',signature);
    END LOOP;
END $push$;
