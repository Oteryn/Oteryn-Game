-- A dormant crystal has no clock in its corpse. Capture the physical removal
-- before either pickup owner publishes its final destination. Only the first
-- successful pickup keeps this origin; a rolled-back move keeps nothing.
CREATE TABLE game_mimar_pickup_origins (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances(item_instance_id),
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    source_kind SMALLINT NOT NULL CHECK (source_kind IN (3,5)),
    observed_at_ms BIGINT NOT NULL CHECK (observed_at_ms > 0),
    created_xact_id XID8 NOT NULL
);
REVOKE ALL ON game_mimar_pickup_origins FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT SELECT ON game_mimar_pickup_origins TO oteryn_game_runtime, oteryn_game_control;

-- Record ambiguous legacy clocks once at upgrade. Looking up the sparse
-- retained set avoids scanning historical TRANSFER receipts on each pickup.
CREATE TABLE game_mimar_preexisting_pickups (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances(item_instance_id)
);
REVOKE ALL ON game_mimar_preexisting_pickups FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT SELECT ON game_mimar_preexisting_pickups TO oteryn_game_runtime, oteryn_game_control;

CREATE FUNCTION game_mimar_capture_pickup_origin() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE channel UUID; source SMALLINT;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM game_item_instances i WHERE i.item_instance_id=OLD.item_instance_id
        AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=
            ('Item','oteryn:item.tibia.i54267','definition-r1') AND i.quantity=1 AND i.lifecycle=1)
        OR EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id=OLD.item_instance_id)
        OR EXISTS (SELECT 1 FROM game_mimar_preexisting_pickups WHERE item_instance_id=OLD.item_instance_id)
    THEN RETURN OLD; END IF;
    IF TG_TABLE_NAME='game_item_ground_locations' THEN
        source := 3;
        IF OLD.scope_kind=1 THEN channel := OLD.channel_id; END IF;
    ELSE
        source := 5;
        SELECT g.channel_id INTO channel FROM game_item_ground_locations g
         WHERE g.world_id=OLD.world_id AND g.scope_kind=1
           AND g.item_instance_id=CASE WHEN TG_TABLE_NAME='game_item_nested_entries'
               THEN (SELECT c.corpse FROM game_corpse_loot_origin(OLD.item_instance_id,OLD.world_id) c)
               ELSE OLD.parent_item_instance_id END;
    END IF;
    IF channel IS NULL THEN RETURN OLD; END IF;
    INSERT INTO game_mimar_pickup_origins VALUES (OLD.item_instance_id,OLD.world_id,channel,source,
        floor(extract(epoch FROM clock_timestamp())*1000)::BIGINT,pg_current_xact_id())
    ON CONFLICT (item_instance_id) DO UPDATE SET world_id=EXCLUDED.world_id,channel_id=EXCLUDED.channel_id,
        source_kind=EXCLUDED.source_kind,observed_at_ms=EXCLUDED.observed_at_ms,created_xact_id=EXCLUDED.created_xact_id;
    RETURN OLD;
END $$;
CREATE TRIGGER game_mimar_capture_ground AFTER DELETE ON game_item_ground_locations
    FOR EACH ROW EXECUTE FUNCTION game_mimar_capture_pickup_origin();
CREATE TRIGGER game_mimar_capture_corpse AFTER DELETE ON game_item_corpse_container_entries
    FOR EACH ROW EXECUTE FUNCTION game_mimar_capture_pickup_origin();

-- Nested Quick Loot resolves its corpse through the edge being deleted.
CREATE TRIGGER game_mimar_capture_nested BEFORE DELETE ON game_item_nested_entries
    FOR EACH ROW EXECUTE FUNCTION game_mimar_capture_pickup_origin();

-- Install the removal triggers before the snapshot. Their DDL locks fence
-- concurrent pickups throughout this migration transaction.
INSERT INTO game_mimar_preexisting_pickups
SELECT i.item_instance_id FROM game_item_instances i
WHERE (i.definition_family,i.definition_production_key,i.definition_revision_ref)=
    ('Item','oteryn:item.tibia.i54267','definition-r1') AND i.lifecycle=1 AND (
    EXISTS (SELECT 1 FROM game_item_loop_move_lines l JOIN game_item_loop_move_receipts r USING(transaction_id)
        WHERE l.item_instance_id=i.item_instance_id AND r.operation=5 AND l.from_kind IN (3,5) AND l.to_kind IN (1,2)
          AND l.quantity_before=1 AND l.quantity_after=1)
    OR EXISTS (SELECT 1 FROM game_item_transfer_receipts r WHERE r.source_item_instance_id=i.item_instance_id
        AND r.shape=2 AND r.source_quantity_before=1 AND r.source_quantity_after=1)
);

-- Walk only ordinary backpack entries. Other possessions (Inbox, House,
-- equipped quiver) can also have a Character owner, but are different routes.
CREATE FUNCTION game_mimar_backpack_owner(p_item UUID) RETURNS UUID
LANGUAGE sql STABLE STRICT SET search_path=pg_catalog,public,pg_temp AS $$
    WITH RECURSIVE up(item,depth) AS (
        SELECT p_item,0
        UNION ALL
        SELECT edge.parent_item_instance_id,up.depth+1 FROM up
        CROSS JOIN LATERAL (
            SELECT e.parent_item_instance_id FROM game_item_container_entries e WHERE e.item_instance_id=up.item
            UNION ALL
            SELECT n.parent_item_instance_id FROM game_item_nested_entries n WHERE n.item_instance_id=up.item
        ) edge WHERE up.depth<8
    )
    SELECT s.character_id FROM up JOIN game_item_container_slots s ON s.item_instance_id=up.item WHERE up.depth>0
$$;

-- The loop receipt itself owns the event id. TRANSFER has a separate, stamped
-- audit event and reservation. Bind neither route to an application-supplied clock.
CREATE FUNCTION game_mimar_first_move_facts(p_transaction UUID,p_item UUID,p_owner TEXT)
RETURNS TABLE(source_ordinal INTEGER,deadline BIGINT,digest BYTEA)
LANGUAGE sql STABLE STRICT SET search_path=pg_catalog,public,pg_temp AS $$
    WITH moved AS (
        SELECT o.*,i.state_revision,game_mimar_backpack_owner(i.item_instance_id) AS character_id
        FROM game_mimar_pickup_origins o JOIN game_item_instances i USING(item_instance_id,world_id)
        WHERE o.item_instance_id=p_item AND o.created_xact_id=pg_current_xact_id()
          AND i.last_transaction_id=p_transaction AND i.quantity=1 AND i.lifecycle=1
          -- Existing carried crystals have no dependable historical deletion clock.
          -- A later pickup cannot turn a previous whole pickup into a fresh timer.
          AND NOT EXISTS (SELECT 1 FROM game_mimar_preexisting_pickups old WHERE old.item_instance_id=p_item)
          AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=
              ('Item','oteryn:item.tibia.i54267','definition-r1')
    )
    SELECT l.line_ordinal::INTEGER,m.observed_at_ms+30000,r.content_digest
    FROM moved m JOIN game_item_loop_move_lines l USING(item_instance_id)
    JOIN game_item_loop_move_receipts r USING(transaction_id)
    WHERE p_owner='move' AND r.transaction_id=p_transaction AND r.operation=5 AND r.scope_kind=1
      AND r.world_id=m.world_id AND r.channel_id=m.channel_id AND r.character_id=m.character_id
      AND r.created_xact_id=m.created_xact_id AND l.created_xact_id=r.created_xact_id
      AND (l.definition_family,l.definition_production_key,l.definition_revision_ref)=
          ('Item','oteryn:item.tibia.i54267','definition-r1')
      AND l.from_kind=m.source_kind AND l.to_kind IN (1,2) AND l.quantity_before=1 AND l.quantity_after=1
      AND l.state_revision_before+1=m.state_revision AND r.content_digest<>decode(repeat('00',32),'hex')
    UNION ALL
    SELECT 1,m.observed_at_ms+30000,activation.server_artifact_digest
    FROM moved m JOIN game_item_transfer_receipts r ON r.source_item_instance_id=m.item_instance_id
    JOIN game_item_transfer_reservations v ON (v.transaction_id,v.event_id,v.game_session_id,v.command_id,v.character_id)
        =(r.transaction_id,r.event_id,r.game_session_id,r.command_id,r.character_id)
    JOIN game_item_audit_outbox a ON a.event_id=r.event_id AND a.transaction_id=r.transaction_id
       AND a.item_instance_id=r.source_item_instance_id AND a.occurred_at=r.occurred_at
       AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id
    CROSS JOIN LATERAL (SELECT c.server_artifact_digest FROM game_content_activations c
       WHERE c.world_id=m.world_id AND c.channel_id=m.channel_id ORDER BY c.activation_sequence DESC LIMIT 1) activation
    WHERE p_owner='transfer' AND r.transaction_id=p_transaction AND r.created_xact_id=m.created_xact_id
      AND r.shape=2 AND r.source_quantity_before=1 AND r.source_quantity_after=1 AND r.receiver_item_instance_id IS NULL
      AND r.character_id=m.character_id AND v.world_id=m.world_id AND v.channel_id=m.channel_id
      AND v.source_kind=0 AND v.scope_kind=1 AND v.destination_kind=2 AND v.source_item_instance_id=m.item_instance_id
      AND activation.server_artifact_digest<>decode(repeat('00',32),'hex')
$$;

CREATE FUNCTION game_mimar_arm_first_move_decay(p_transaction UUID,p_item UUID,p_owner TEXT)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE f RECORD;
BEGIN
    -- The first pickup predates physical-origin capture. Preserve its previous
    -- custody behavior without starting a second clock or changing any schedule.
    IF EXISTS (SELECT 1 FROM game_mimar_preexisting_pickups WHERE item_instance_id=p_item) THEN RETURN; END IF;
    -- The owner can move an armed instance again. Its one schedule survives.
    IF EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules s WHERE s.item_instance_id=p_item
        AND s.definition_production_key='oteryn:item.tibia.i54267') THEN
        IF (p_owner='move' AND EXISTS (
            SELECT 1 FROM game_item_loop_move_receipts r JOIN game_item_loop_move_lines l USING(transaction_id)
            WHERE r.transaction_id=p_transaction AND l.item_instance_id=p_item AND r.operation=5 AND r.scope_kind=1
              AND r.created_xact_id=pg_current_xact_id() AND l.created_xact_id=r.created_xact_id
              AND l.from_kind IN (3,5) AND l.to_kind IN (1,2) AND l.quantity_before=1 AND l.quantity_after=1
              AND r.character_id=game_mimar_backpack_owner(p_item)))
           OR (p_owner='transfer' AND EXISTS (
            SELECT 1 FROM game_item_transfer_receipts r JOIN game_item_transfer_reservations v USING(transaction_id)
            WHERE r.transaction_id=p_transaction AND r.source_item_instance_id=p_item AND r.shape=2
              AND v.source_kind=0 AND v.scope_kind=1 AND r.created_xact_id=pg_current_xact_id()
              AND r.character_id=game_mimar_backpack_owner(p_item)))
        THEN RETURN; END IF;
        RAISE EXCEPTION 'armed crystal pickup requires its current Channel receipt' USING ERRCODE='23514';
    END IF;
    SELECT * INTO f FROM game_mimar_first_move_facts(p_transaction,p_item,p_owner);
    IF NOT FOUND THEN RAISE EXCEPTION 'crystal deadline requires this Channel pickup' USING ERRCODE='23514'; END IF;
    INSERT INTO game_spell_item_temporal_schedules(item_instance_id,source_transaction_id,source_ordinal,
        duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,content_digest)
    VALUES(p_item,p_transaction,f.source_ordinal,30000,f.deadline,'Item','oteryn:item.tibia.i54267','definition-r1',f.digest);
END $$;

-- A caller cannot omit the timer on pickup, even through SQL. Clear the
-- transient origin after an unrelated removal (including a move across Ground).
CREATE FUNCTION game_mimar_require_first_move() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id=NEW.item_instance_id
        AND definition_production_key='oteryn:item.tibia.i54267')
    THEN RETURN NULL; END IF;
    IF game_mimar_backpack_owner(NEW.item_instance_id) IS NOT NULL THEN
        RAISE EXCEPTION 'crystal pickup is missing its terminal deadline' USING ERRCODE='23514';
    END IF;
    DELETE FROM game_mimar_pickup_origins WHERE item_instance_id=NEW.item_instance_id
      AND created_xact_id=pg_current_xact_id();
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_mimar_require_first_move AFTER INSERT OR UPDATE ON game_mimar_pickup_origins
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_mimar_require_first_move();

DO $migration$
DECLARE body TEXT; old TEXT; addition TEXT; patch RECORD;
BEGIN
    body:=pg_get_functiondef('game_spell_item_temporal_schedule_proven()'::regprocedure);
    old:='IF NEW.definition_production_key=''oteryn:item.tibia.i12804'' THEN';
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN RAISE EXCEPTION 'missing molten gold timer proof'; END IF;
    EXECUTE replace(body,old,$proof$
    IF NEW.definition_production_key='oteryn:item.tibia.i54267' THEN
        IF NEW.definition_family='Item' AND NEW.definition_revision='definition-r1' AND NEW.duration_millis=30000
          AND num_nonnulls(NEW.target_family,NEW.target_production_key,NEW.target_revision)=0
          AND NEW.created_xact_id=pg_current_xact_id()
          AND EXISTS (SELECT 1 FROM (VALUES ('move'),('transfer')) o(owner)
              CROSS JOIN LATERAL game_mimar_first_move_facts(NEW.source_transaction_id,NEW.item_instance_id,o.owner) f
              WHERE (f.source_ordinal,f.deadline,f.digest)=(NEW.source_ordinal,NEW.expires_at_unix_ms,NEW.content_digest))
        THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'crystal deadline lacks its exact first pickup' USING ERRCODE='23514';
    END IF;
$proof$||old);
    -- A ground stack keeps the generation of its placement after takeover.
    -- The outer predicate still proves the exact current assignment and stack.
    body:=pg_get_functiondef('game_event_item_timer_ground_current(uuid,uuid,uuid,numeric,bigint)'::regprocedure);
    old:='OR EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules p JOIN game_item_consume_transform_records r';
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN RAISE EXCEPTION 'missing Ground timer source proof'; END IF;
    EXECUTE replace(body,old,$proof$
     OR EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules s
          JOIN game_mimar_pickup_origins o USING(item_instance_id,created_xact_id)
          JOIN game_item_instances i USING(item_instance_id,world_id)
          WHERE s.item_instance_id=p_item AND o.world_id=p_world AND a.scope_kind=1 AND g.scope_kind=1
            AND g.runtime_scope_ownership_generation<p_generation
            AND (s.definition_family,s.definition_production_key,s.definition_revision)=
                ('Item','oteryn:item.tibia.i54267','definition-r1')
            AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=
                (s.definition_family,s.definition_production_key,s.definition_revision)
            AND num_nonnulls(s.target_family,s.target_production_key,s.target_revision)=0
            AND s.duration_millis=30000 AND s.expires_at_unix_ms=o.observed_at_ms+30000)
     $proof$||old);
    -- Session-bound direct entries require their current backpack slot. Keep
    -- the slot stable through retirement and retry if a custody move holds it.
    body:=pg_get_functiondef('game_spell_item_temporal_capture()'::regprocedure);
    old:='AND e.character_id=r.character_id AND e.parent_item_instance_id=r.source_parent AND e.placement_ordinal=r.source_ordinal)';
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN RAISE EXCEPTION 'missing carried timer source proof'; END IF;
    EXECUTE replace(body,old,left(old,-1)||$proof$
    AND CASE WHEN p.definition_production_key='oteryn:item.tibia.i54267' THEN EXISTS (
        SELECT 1 FROM game_item_container_slots b
        WHERE (b.item_instance_id,b.world_id,b.character_id)=(e.parent_item_instance_id,e.world_id,e.character_id)
        FOR KEY SHARE OF b NOWAIT) ELSE TRUE END)$proof$);
    FOR patch IN SELECT * FROM (VALUES
        ('game_item_loop_line_admit()', ' IN (''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_temple_scroll_capture(game_item_instances,uuid)', ' NOT IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_temple_scroll_receipt_proven(game_spell_item_temporal_receipts)', ' NOT IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_temple_scroll_expire_due(uuid,uuid,numeric,integer)', ' IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_character_inbox_remove()', ' IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_character_depot_remove()', ' IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_house_location_proven()', ' IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')'),
        ('game_item_corpse_entry_removal_proven()', ' IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'')')
    ) p(signature,predicate) LOOP
        body:=pg_get_functiondef(patch.signature::regprocedure);
        old:='p.definition_production_key'||patch.predicate;
        addition:=left(old,-1)||',''oteryn:item.tibia.i54267'')';
        IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN
            RAISE EXCEPTION 'missing exact terminal Item timer predicate in %',patch.signature;
        END IF;
        EXECUTE replace(body,old,addition);
    END LOOP;
END $migration$;
REVOKE ALL ON FUNCTION game_mimar_capture_pickup_origin(),game_mimar_backpack_owner(uuid),
    game_mimar_first_move_facts(uuid,uuid,text),game_mimar_arm_first_move_decay(uuid,uuid,text),
    game_mimar_require_first_move() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_mimar_first_move_facts(uuid,uuid,text),game_mimar_backpack_owner(uuid),
    game_mimar_arm_first_move_decay(uuid,uuid,text) TO oteryn_game_runtime;
