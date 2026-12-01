-- One immutable, audited retirement of the exact arriving Ground stack.
CREATE TABLE game_quest_ground_add_receipts (
    transaction_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(transaction_id)),
    event_id UUID NOT NULL UNIQUE CHECK (game_character_is_uuid_v7(event_id)),
    move_transaction_id UUID NOT NULL UNIQUE REFERENCES game_item_loop_move_receipts,
    transition_key TEXT NOT NULL CHECK (transition_key LIKE 'oteryn:quest-transition/ground-add/%'),
    item_instance_id UUID NOT NULL REFERENCES game_item_instances,
    input_before JSONB NOT NULL CHECK (jsonb_typeof(input_before)='object' AND octet_length(input_before::text)<=16384),
    placement BYTEA NOT NULL CHECK (octet_length(placement)=40),
    reset_epoch BIGINT NOT NULL CHECK (reset_epoch>=0),
    recipient UUID REFERENCES game_character_roots,
    recipient_session UUID,
    recipient_lease_generation NUMERIC(20,0) CHECK (recipient_lease_generation>0),
    recipient_actor BYTEA CHECK (octet_length(recipient_actor)=16),
    recipient_movement_revision NUMERIC(20,0) CHECK (recipient_movement_revision>=0),
    frame_digest BYTEA NOT NULL CHECK (octet_length(frame_digest)=32),
    destination BYTEA CHECK (octet_length(destination)=10),
    occurred_at BIGINT NOT NULL CHECK (occurred_at>0),
    envelope_sha256 BYTEA NOT NULL CHECK (octet_length(envelope_sha256)=32),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    CHECK (num_nonnulls(recipient,recipient_session,recipient_lease_generation,
                        recipient_actor,recipient_movement_revision,destination) IN (0,6))
);
CREATE INDEX game_quest_ground_add_item_idx ON game_quest_ground_add_receipts(item_instance_id);
CREATE INDEX game_quest_ground_add_recipient_idx ON game_quest_ground_add_receipts(recipient);

CREATE FUNCTION game_quest_ground_add_admit() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE i game_item_instances%ROWTYPE; g game_item_ground_locations%ROWTYPE;
BEGIN
    NEW.created_xact_id := pg_current_xact_id();
    SELECT * INTO STRICT i FROM game_item_instances WHERE item_instance_id=NEW.item_instance_id FOR UPDATE;
    SELECT * INTO STRICT g FROM game_item_ground_locations WHERE item_instance_id=NEW.item_instance_id;
    IF i.lifecycle<>1 OR i.definition_family<>'Item' OR i.definition_revision_ref<>'definition-r1'
      OR to_jsonb(i) IS DISTINCT FROM NEW.input_before->'item'
      OR to_jsonb(g) IS DISTINCT FROM NEW.input_before->'ground'
      OR g.map_revision<>'sha256:'||encode(substring(NEW.placement FROM 1 FOR 32),'hex')
      OR g.spatial_position<>int4send(get_byte(NEW.placement,34)*256+get_byte(NEW.placement,35))
         ||int4send(get_byte(NEW.placement,36)*256+get_byte(NEW.placement,37))
         ||int2send((-get_byte(NEW.placement,38))::smallint)
      OR NOT game_item_loop_drop_ref(g.corpse_ref)
      OR NOT EXISTS (
          SELECT 1 FROM game_item_loop_move_receipts m JOIN game_item_loop_move_lines l USING(transaction_id)
          WHERE m.transaction_id=NEW.move_transaction_id AND m.created_xact_id=pg_current_xact_id()
            AND m.world_id=i.world_id AND g.world_id=m.world_id AND g.channel_id=m.channel_id
            AND g.runtime_scope_ownership_generation=m.scope_generation
            AND game_world_reset_map_epoch_current(m.world_id,NEW.reset_epoch)
            AND l.to_kind=3 AND l.item_instance_id=i.item_instance_id
            AND l.definition_production_key=i.definition_production_key
            AND l.quantity_after=i.quantity AND l.to_spatial_position=g.spatial_position)
      OR EXISTS (SELECT 1 FROM game_item_keys WHERE item_instance_id=i.item_instance_id)
      OR EXISTS (SELECT 1 FROM game_item_texts WHERE item_instance_id=i.item_instance_id)
      OR EXISTS (SELECT 1 FROM game_item_timed_states WHERE item_instance_id=i.item_instance_id)
      OR EXISTS (SELECT 1 FROM game_item_imbuements WHERE item_instance_id=i.item_instance_id)
      OR EXISTS (SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id)
      OR EXISTS (SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=i.item_instance_id)
    THEN RAISE EXCEPTION 'ground AddItem requires the exact unencumbered arrival' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END $$;

CREATE FUNCTION game_quest_ground_add_complete(p_transaction UUID) RETURNS void LANGUAGE plpgsql AS $$
DECLARE r game_quest_ground_add_receipts%ROWTYPE; i game_item_instances%ROWTYPE;
BEGIN
    SELECT * INTO STRICT r FROM game_quest_ground_add_receipts WHERE transaction_id=p_transaction;
    SELECT * INTO STRICT i FROM game_item_instances WHERE item_instance_id=r.item_instance_id;
    IF r.created_xact_id<>pg_current_xact_id()
      OR i.last_transaction_id IS DISTINCT FROM r.transaction_id OR i.lifecycle<>2 OR i.quantity<>0
      OR i.state_revision<>(r.input_before->'item'->>'state_revision')::numeric+1
      OR EXISTS (SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=i.item_instance_id)
      OR NOT EXISTS (SELECT 1 FROM game_item_audit_outbox a
          WHERE a.event_id=r.event_id AND a.transaction_id=r.transaction_id
            AND a.item_instance_id=i.item_instance_id AND a.envelope_sha256=r.envelope_sha256
            AND a.occurred_at=r.occurred_at AND a.created_xact_id=pg_current_xact_id()
            AND a.transaction_ordinal=1 AND a.transaction_count=1 AND a.publication_state=1)
      OR (r.recipient IS NOT NULL AND NOT EXISTS (
          SELECT 1 FROM game_character_last_positions p
          WHERE p.character_id=r.recipient AND p.world_id=i.world_id
            AND int4send(p.tile_x)||int4send(p.tile_y)||int2send((-p.tile_floor)::smallint)=r.destination
            AND to_jsonb(p.coordinate_frame_digest)=r.input_before->'ground'->'native_room_placement_context'
            AND p.map_revision_digest=sha256(convert_to(r.input_before->'ground'->>'map_revision','UTF8'))
            AND 'sha256:'||encode(p.server_artifact_digest,'hex')=r.input_before->'ground'->>'content_revision'
      ))
    THEN RAISE EXCEPTION 'ground AddItem requires retirement, atomic audit and any accepted landing' USING ERRCODE='23514'; END IF;
END $$;

CREATE FUNCTION game_quest_ground_add_consistent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM game_quest_ground_add_complete(NEW.transaction_id);
    RETURN NULL;
END $$;

CREATE TRIGGER game_quest_ground_add_admit BEFORE INSERT ON game_quest_ground_add_receipts
    FOR EACH ROW EXECUTE FUNCTION game_quest_ground_add_admit();
CREATE CONSTRAINT TRIGGER game_quest_ground_add_consistent AFTER INSERT ON game_quest_ground_add_receipts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_quest_ground_add_consistent();
CREATE TRIGGER game_quest_ground_add_immutable BEFORE UPDATE OR DELETE ON game_quest_ground_add_receipts
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_quest_ground_add_no_truncate BEFORE TRUNCATE ON game_quest_ground_add_receipts
    EXECUTE FUNCTION game_item_reject_truncate();

DO $migration$
DECLARE n TEXT; body TEXT; arm TEXT; at INTEGER;
BEGIN
    FOREACH n IN ARRAY ARRAY['game_item_instance_guard','game_item_instance_change_proven','game_item_ground_removal_proven'] LOOP
        body := pg_get_functiondef((n||'()')::regprocedure);
        at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
        IF at=0 THEN RAISE EXCEPTION 'missing ground AddItem predecessor %',n; END IF;
        IF n='game_item_instance_guard' THEN
            arm := $arm$
                IF TG_OP='UPDATE' AND EXISTS (SELECT 1 FROM game_quest_ground_add_receipts r
                    WHERE r.transaction_id=NEW.last_transaction_id AND r.item_instance_id=OLD.item_instance_id
                      AND r.created_xact_id=pg_current_xact_id() AND r.input_before->'item'=to_jsonb(OLD)) THEN
                    IF (to_jsonb(NEW)-ARRAY['quantity','lifecycle','last_transaction_id'])
                         IS DISTINCT FROM (to_jsonb(OLD)-ARRAY['quantity','lifecycle','last_transaction_id'])
                    THEN RAISE EXCEPTION 'ground AddItem changed unrelated item state' USING ERRCODE='23514'; END IF;
                    NEW.state_revision := OLD.state_revision+1;
                    RETURN NEW;
                END IF;
            $arm$;
        ELSIF n='game_item_instance_change_proven' THEN
            arm := $arm$
                IF EXISTS (SELECT 1 FROM game_quest_ground_add_receipts r
                    WHERE r.transaction_id=NEW.last_transaction_id AND r.item_instance_id=OLD.item_instance_id
                      AND r.created_xact_id=pg_current_xact_id() AND r.input_before->'item'=to_jsonb(OLD)) THEN
                    PERFORM game_quest_ground_add_complete(NEW.last_transaction_id);
                    RETURN NULL;
                END IF;
            $arm$;
        ELSE
            arm := $arm$
                IF EXISTS (SELECT 1 FROM game_quest_ground_add_receipts r
                    WHERE r.item_instance_id=OLD.item_instance_id
                      AND r.created_xact_id=pg_current_xact_id() AND r.input_before->'ground'=to_jsonb(OLD)) THEN
                    PERFORM game_quest_ground_add_complete((SELECT r.transaction_id FROM game_quest_ground_add_receipts r
                        WHERE r.item_instance_id=OLD.item_instance_id AND r.created_xact_id=pg_current_xact_id()
                          AND r.input_before->'ground'=to_jsonb(OLD)));
                    RETURN NULL;
                END IF;
            $arm$;
        END IF;
        EXECUTE overlay(body placing E'BEGIN\n'||arm FROM at FOR 5);
    END LOOP;
    FOREACH n IN ARRAY ARRAY['game_character_quest_receipts_cause_kind_check',
        'game_character_quest_receipt_cause_shape','game_character_quest_receipts_cause_id_check'] LOOP
        SELECT pg_get_constraintdef(oid) INTO STRICT body FROM pg_constraint
         WHERE conrelid='game_character_quest_receipts'::regclass AND conname=n;
        EXECUTE format('ALTER TABLE game_character_quest_receipts DROP CONSTRAINT %I',n);
        EXECUTE format('ALTER TABLE game_character_quest_receipts ADD CONSTRAINT %I CHECK (((cause_kind<>''ground_add'' AND %s) OR
          (cause_kind=''ground_add'' AND cause_ordinal=0 AND game_character_is_uuid_v7(cause_id)
          AND NOT completes AND level_after=level_before AND experience_after=experience_before)) IS TRUE)',n,substr(body,7));
    END LOOP;
END $migration$;

CREATE FUNCTION game_quest_ground_add_journal() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM game_quest_ground_add_receipts r
        WHERE r.transaction_id=NEW.cause_id AND r.transition_key=NEW.transition_key
          AND r.recipient=NEW.character_id AND r.created_xact_id=pg_current_xact_id()) THEN
        RAISE EXCEPTION 'ground AddItem journal requires its exact recipient and retirement' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER game_quest_ground_add_journal BEFORE INSERT ON game_character_quest_receipts
    FOR EACH ROW WHEN (NEW.cause_kind='ground_add') EXECUTE FUNCTION game_quest_ground_add_journal();

DO $migration$
DECLARE n TEXT;
BEGIN
    FOREACH n IN ARRAY ARRAY['game_quest_ground_add_admit()', 'game_quest_ground_add_complete(uuid)',
      'game_quest_ground_add_consistent()', 'game_quest_ground_add_journal()'] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',n,current_schema());
    END LOOP;
END $migration$;
REVOKE ALL ON game_quest_ground_add_receipts FROM PUBLIC;
REVOKE ALL ON FUNCTION game_quest_ground_add_admit(),game_quest_ground_add_complete(UUID),
    game_quest_ground_add_consistent(),game_quest_ground_add_journal() FROM PUBLIC;
GRANT SELECT,INSERT ON game_quest_ground_add_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_quest_ground_add_receipts TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_quest_ground_add_complete(UUID) TO oteryn_game_runtime;
