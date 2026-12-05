-- A creature step owns a whole Ground item in its existing scope transaction.
CREATE TABLE game_monster_item_push_receipts (
    transaction_id uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(transaction_id)),
    item_instance_id uuid NOT NULL REFERENCES game_item_instances(item_instance_id),
    actor_placement bytea NOT NULL CHECK (octet_length(actor_placement) = 16),
    before_item jsonb NOT NULL,
    before_ground jsonb NOT NULL,
    destination bytea CHECK (octet_length(destination) = 10),
    blocks_movement boolean NOT NULL,
    blocks_projectile boolean NOT NULL,
    immovable_block_solid boolean NOT NULL,
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id()
);
CREATE INDEX game_monster_item_push_by_item ON game_monster_item_push_receipts(item_instance_id);
REVOKE ALL ON game_monster_item_push_receipts FROM PUBLIC;
GRANT SELECT, INSERT ON game_monster_item_push_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_monster_item_push_receipts TO oteryn_game_control;

CREATE FUNCTION game_monster_item_push_admit() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    i game_item_instances%ROWTYPE;
    g game_item_ground_locations%ROWTYPE;
BEGIN
    SELECT * INTO STRICT i FROM game_item_instances
      WHERE item_instance_id = NEW.item_instance_id FOR UPDATE;
    SELECT * INTO STRICT g FROM game_item_ground_locations WHERE item_instance_id = NEW.item_instance_id;
    IF NEW.created_xact_id <> pg_current_xact_id() OR i.lifecycle <> 1
       OR to_jsonb(i) IS DISTINCT FROM NEW.before_item OR to_jsonb(g) IS DISTINCT FROM NEW.before_ground
       OR octet_length(g.spatial_position) <> 10 OR NEW.immovable_block_solid
       OR (NEW.destination IS NOT NULL AND (
           substring(NEW.destination from 9) <> substring(g.spatial_position from 9)
           OR abs(('x'||encode(substring(NEW.destination from 1 for 4),'hex'))::bit(32)::int::bigint
                - ('x'||encode(substring(g.spatial_position from 1 for 4),'hex'))::bit(32)::int::bigint)
            + abs(('x'||encode(substring(NEW.destination from 5 for 4),'hex'))::bit(32)::int::bigint
                - ('x'||encode(substring(g.spatial_position from 5 for 4),'hex'))::bit(32)::int::bigint) <> 1))
       OR (NEW.destination IS NULL AND (EXISTS (
           SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id = i.item_instance_id
             AND m.loot_purpose_key = 'CORPSE_MATERIALIZATION'
       ) OR EXISTS (
           SELECT 1 FROM game_item_nested_entries e WHERE e.parent_item_instance_id = i.item_instance_id
       ) OR EXISTS (
           SELECT 1 FROM game_item_corpse_container_entries e WHERE e.parent_item_instance_id = i.item_instance_id
       ))) THEN
        RAISE EXCEPTION 'monster push requires unchanged adjacent Ground custody' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END $$;

CREATE FUNCTION game_monster_item_push_proven(r game_monster_item_push_receipts) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT r.created_xact_id = pg_current_xact_id() AND EXISTS (
        SELECT 1 FROM game_item_instances i
        JOIN game_item_transfer_quantity_evidence e USING (item_instance_id)
        LEFT JOIN game_item_ground_locations g USING (item_instance_id)
        WHERE i.item_instance_id = r.item_instance_id AND i.last_transaction_id = r.transaction_id
          AND e.transaction_id = r.transaction_id AND e.quantity_before = (r.before_item->>'quantity')::bigint
          AND i.state_revision = (r.before_item->>'state_revision')::numeric + 1
          AND (to_jsonb(i) - ARRAY['state_revision','last_transaction_id','quantity','lifecycle'])
              = (r.before_item - ARRAY['state_revision','last_transaction_id','quantity','lifecycle'])
          AND CASE WHEN r.destination IS NULL THEN i.lifecycle = 2 AND i.quantity = 0 AND g.item_instance_id IS NULL
              ELSE i.lifecycle = 1 AND i.quantity = e.quantity_before AND g.spatial_position = r.destination
                AND (to_jsonb(g) - ARRAY['spatial_position','stack_ordinal'])
                    = (r.before_ground - ARRAY['spatial_position','stack_ordinal'])
              END
    )
$$;

CREATE FUNCTION game_monster_item_push_receipt_proven() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT game_monster_item_push_proven(NEW) THEN
        RAISE EXCEPTION 'monster push requires exact item and location successor' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END $$;

CREATE FUNCTION game_monster_item_push_ground_current(p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_item_instances i
        JOIN game_item_ground_locations g USING(item_instance_id)
        JOIN game_monster_item_push_receipts r ON r.transaction_id = i.last_transaction_id
          AND r.item_instance_id = i.item_instance_id
        WHERE i.item_instance_id = p_item AND i.lifecycle = 1 AND g.spatial_position = r.destination
          AND (to_jsonb(g) - ARRAY['spatial_position','stack_ordinal','runtime_scope_ownership_generation'])
              = (r.before_ground - ARRAY['spatial_position','stack_ordinal','runtime_scope_ownership_generation'])
          AND (g.runtime_scope_ownership_generation = (r.before_ground->>'runtime_scope_ownership_generation')::numeric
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
            WHERE r.transaction_id = NEW.last_transaction_id AND r.item_instance_id = NEW.item_instance_id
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
      'game_monster_item_push_admit()', 'game_monster_item_push_receipt_proven()',
      'game_monster_item_push_proven(game_monster_item_push_receipts)', 'game_monster_item_push_ground_current(uuid)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime',signature);
    END LOOP;
END $push$;
