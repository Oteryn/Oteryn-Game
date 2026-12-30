-- Reads and guards of the serving node on tables where the runtime role has no right.
-- Each function answers one question, or takes one lock, as the table owner.

-- The House that holds an item on its floor.
CREATE FUNCTION game_item_house_placement(p_item UUID)
RETURNS TABLE(world_id UUID, house_key TEXT) LANGUAGE sql STABLE SECURITY DEFINER AS $$
  SELECT h.world_id,h.house_key FROM game_item_house_interior_locations h WHERE h.item_instance_id=p_item
$$;

CREATE FUNCTION game_house_timed_item_due(p_world UUID, p_house TEXT)
RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
  SELECT EXISTS(SELECT 1 FROM game_item_house_interior_locations h
    JOIN game_item_timed_states t USING(item_instance_id)
    WHERE h.world_id=p_world AND h.house_key=p_house
      AND t.deadline_at<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint)
$$;

CREATE FUNCTION game_house_tile_items(p_world UUID, p_house TEXT, p_position BYTEA)
RETURNS TABLE(definition_production_key TEXT, definition_revision_ref TEXT, stack_ordinal TEXT)
LANGUAGE sql STABLE SECURITY DEFINER AS $$
  SELECT i.definition_production_key,i.definition_revision_ref,h.stack_ordinal::text
  FROM game_item_house_interior_locations h JOIN game_item_instances i USING(item_instance_id,world_id)
  WHERE h.world_id=p_world AND h.house_key=p_house AND h.spatial_position=p_position AND i.lifecycle=1
  ORDER BY h.stack_ordinal LIMIT 513
$$;

CREATE FUNCTION game_account_inbox_market_reserved(p_account UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
  SELECT EXISTS(SELECT 1 FROM game_character_inbox_counters c JOIN game_character_roots r USING(character_id)
    WHERE r.account_id=p_account AND c.market_reserved>0)
$$;

-- The shared row lock holds a switch-off of the feature back until the decision commits.
CREATE FUNCTION game_platform_enforcement_configuration_read_locked()
RETURNS TABLE(enabled BOOLEAN, supported_policy_revision BIGINT)
LANGUAGE sql VOLATILE SECURITY DEFINER AS $$
  SELECT c.enabled,c.supported_policy_revision FROM game_platform_enforcement_configuration c
  WHERE c.singleton FOR SHARE
$$;

-- Marks a decision that a restore lost, for the current reconciled successor generation only.
CREATE FUNCTION game_store_restore_conflict_record(p_operation UUID, p_generation NUMERIC, p_delivery UUID)
RETURNS BIGINT LANGUAGE sql VOLATILE SECURITY DEFINER AS $$
  WITH latest AS (
    SELECT recovery_generation,predecessor_generation,reconciled_at
    FROM game_character_recovery_admissions ORDER BY recovery_generation DESC LIMIT 1
  ), restored AS (
    SELECT reconciled_at FROM latest WHERE recovery_generation=p_generation AND predecessor_generation>0
  ), marked AS (
    INSERT INTO game_store_restore_conflicts(operation_id,delivery_operation_id)
    SELECT p_operation,p_delivery FROM restored ON CONFLICT DO NOTHING
  ) SELECT reconciled_at/1000 FROM restored
$$;

-- Stops a new content activation until the Bazaar transaction ends; readers go on.
CREATE FUNCTION game_bazaar_content_lock()
RETURNS VOID LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
BEGIN
  LOCK TABLE game_content_activations IN SHARE MODE;
END $$;

-- The Inbox fill of a Character, locked until commit.
CREATE FUNCTION game_bazaar_inbox_lock(p_character UUID)
RETURNS NUMERIC LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
DECLARE filled NUMERIC;
BEGIN
  INSERT INTO game_character_inbox_counters(character_id) VALUES(p_character) ON CONFLICT DO NOTHING;
  SELECT c.committed INTO STRICT filled FROM game_character_inbox_counters c
    WHERE c.character_id=p_character FOR UPDATE;
  RETURN filled;
END $$;

-- Delivers only the item, Character and World of a transition written by this transaction.
CREATE FUNCTION game_bazaar_inbox_deliver(p_transaction UUID)
RETURNS VOID LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
DECLARE p RECORD;
BEGIN
  SELECT t.item_instance_id,t.destination_character_id,t.operation_id,t.kind,e.world_id INTO p
    FROM game_bazaar_item_transitions t JOIN game_bazaar_escrows e USING(escrow_id)
    WHERE t.transaction_id=p_transaction AND t.created_xact_id=pg_current_xact_id()
      AND t.kind IN('DELIVER','RETURN');
  IF NOT FOUND THEN
    RAISE EXCEPTION 'Bazaar delivery requires its exact current operation' USING ERRCODE='23514';
  END IF;
  PERFORM game_character_inbox_deliver(p.item_instance_id,p.destination_character_id,p.world_id,
    CASE p.kind WHEN 'DELIVER' THEN 'BAZAAR_DELIVERY' ELSE 'BAZAAR_RETURN' END,p.operation_id::text);
END $$;

-- The new revision of an item that a transition written by this transaction moves. The runtime role
-- may not set the revision itself, and the item guard accepts only this exact change.
CREATE FUNCTION game_bazaar_item_successor(p_transaction UUID)
RETURNS VOID LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
BEGIN
  UPDATE game_item_instances i SET state_revision=i.state_revision+1,last_transaction_id=p.transaction_id,
      quantity=CASE WHEN p.split THEN i.quantity-p.quantity ELSE i.quantity END
    FROM game_bazaar_item_transitions p
    WHERE p.transaction_id=p_transaction AND p.created_xact_id=pg_current_xact_id()
      AND i.item_instance_id=p.source_item_instance_id
      AND i.last_transaction_id IS DISTINCT FROM p.transaction_id;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'Bazaar item successor requires its exact current operation' USING ERRCODE='23514';
  END IF;
END $$;

-- Changes a corpse into the spent one of a skinning record written by this transaction.
CREATE FUNCTION game_corpse_skinning_transform(p_transaction UUID)
RETURNS VOID LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
BEGIN
  UPDATE game_item_instances i SET definition_production_key=s.spent_key,definition_revision_ref=s.spent_revision,
      state_revision=i.state_revision+1,last_transaction_id=s.transaction_id
    FROM game_corpse_skinning_records s
    WHERE s.transaction_id=p_transaction AND s.created_xact_id=pg_current_xact_id()
      AND i.item_instance_id=s.corpse_item_instance_id
      AND i.last_transaction_id IS DISTINCT FROM s.transaction_id;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'skinned corpse requires its exact current record' USING ERRCODE='23514';
  END IF;
END $$;

-- Retires the items that a Dawnport departure written by this transaction removed. The departure
-- proof requires their next revision, which the runtime role may not set itself.
CREATE FUNCTION game_dawnport_items_retire(p_transaction UUID)
RETURNS VOID LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
BEGIN
  UPDATE game_item_instances i SET quantity=0,lifecycle=2,state_revision=i.state_revision+1,
      last_transaction_id=d.transaction_id
    FROM game_dawnport_departures d, LATERAL jsonb_array_elements(d.removed) l
    WHERE d.transaction_id=p_transaction AND d.created_xact_id=pg_current_xact_id()
      AND i.item_instance_id=(l->'before'->>'item_instance_id')::uuid
      AND i.last_transaction_id IS DISTINCT FROM d.transaction_id;
END $$;

-- An ended node registration never becomes current again.
CREATE FUNCTION game_node_registration_ended(p_node UUID, p_revision NUMERIC)
RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
  SELECT EXISTS(SELECT 1 FROM game_node_registrations n JOIN game_node_registration_endings e USING(node_id)
    WHERE n.node_id=p_node AND n.registration_revision=p_revision AND n.state<>1)
$$;

DO $$
DECLARE
    signature TEXT;
BEGIN
    FOREACH signature IN ARRAY ARRAY[
        'game_item_house_placement(UUID)',
        'game_house_timed_item_due(UUID, TEXT)',
        'game_house_tile_items(UUID, TEXT, BYTEA)',
        'game_account_inbox_market_reserved(UUID)',
        'game_platform_enforcement_configuration_read_locked()',
        'game_store_restore_conflict_record(UUID, NUMERIC, UUID)',
        'game_bazaar_content_lock()',
        'game_bazaar_inbox_lock(UUID)',
        'game_bazaar_inbox_deliver(UUID)',
        'game_bazaar_item_successor(UUID)',
        'game_corpse_skinning_transform(UUID)',
        'game_dawnport_items_retire(UUID)',
        'game_node_registration_ended(UUID, NUMERIC)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp', signature, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', signature);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime', signature);
    END LOOP;
END $$;
-- The restore command of the control login records the same conflicts.
GRANT EXECUTE ON FUNCTION game_store_restore_conflict_record(UUID, NUMERIC, UUID) TO oteryn_game_control;

-- These two only check and raise. As the invoker, the first may not call the location check and
-- the second may not read the Inbox deliveries, so every Bazaar escrow, delivery and return failed.
ALTER FUNCTION game_bazaar_location_guard() SECURITY DEFINER;
ALTER FUNCTION game_bazaar_item_complete(UUID) SECURITY DEFINER;
REVOKE ALL ON FUNCTION game_bazaar_location_guard(),game_bazaar_item_complete(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_bazaar_item_complete(UUID) TO oteryn_game_runtime;

-- The House dispenser checks read House tables, and the Spite and Remorse source steps ask for the
-- node registration history. These four only check.
ALTER FUNCTION game_item_dispenser_target_custody(game_item_consume_transform_records) SECURITY DEFINER;
ALTER FUNCTION game_item_dispenser_consistent() SECURITY DEFINER;
ALTER FUNCTION game_spite_source_step_input_matches(game_quest_callback_consumptions,game_item_instances,
  game_item_ground_locations) SECURITY DEFINER;
ALTER FUNCTION game_remorse_source_step_input_matches(game_quest_callback_consumptions,game_item_instances,
  game_item_ground_locations) SECURITY DEFINER;

-- These two lock item location rows, which needs an UPDATE right the runtime role does not have.
-- Both prove the raid firing or the arrival receipt themselves; the role already may call them.
ALTER FUNCTION game_elemental_arrival_retire_loot(UUID,UUID,UUID,UUID,UUID,BIGINT,BYTEA,BIGINT,TEXT) SECURITY DEFINER;
ALTER FUNCTION game_feroxa_clear_ground_batch(UUID,UUID,UUID,NUMERIC,SMALLINT,BIGINT,TEXT,TEXT,BYTEA,BYTEA)
  SECURITY DEFINER;
DO $$
BEGIN
    EXECUTE format('ALTER FUNCTION game_feroxa_clear_ground_batch(UUID,UUID,UUID,NUMERIC,SMALLINT,BIGINT,TEXT,TEXT,BYTEA,BYTEA) SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $$;
