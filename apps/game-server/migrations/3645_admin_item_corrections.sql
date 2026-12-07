-- Restricted custody is a physical location for the exact existing instance.
-- The row also proves which backpack entry this transaction removed.
CREATE TABLE game_admin_item_confiscations (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances(item_instance_id),
    issuer TEXT NOT NULL CHECK (octet_length(issuer) BETWEEN 1 AND 256),
    operation_id UUID NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    intent_digest TEXT NOT NULL CHECK (octet_length(intent_digest)=43),
    line_id UUID NOT NULL CHECK (game_character_is_uuid_v7(line_id)),
    account_id UUID NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    world_id UUID NOT NULL,
    lease_generation NUMERIC(20,0) NOT NULL,
    prior_custody JSONB NOT NULL,
    prior_revision NUMERIC(20,0) NOT NULL CHECK (prior_revision BETWEEN 1 AND 18446744073709551614),
    custody_revision NUMERIC(20,0) GENERATED ALWAYS AS (prior_revision+1) STORED,
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE (issuer,operation_id),
    UNIQUE (issuer,line_id)
);
CREATE INDEX game_admin_item_confiscations_character ON game_admin_item_confiscations(character_id);
REVOKE ALL ON game_admin_item_confiscations FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT SELECT ON game_admin_item_confiscations TO oteryn_game_runtime;
CREATE TRIGGER game_admin_item_confiscation_immutable BEFORE UPDATE OR DELETE
    ON game_admin_item_confiscations FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_admin_item_confiscation_no_truncate BEFORE TRUNCATE
    ON game_admin_item_confiscations FOR EACH STATEMENT EXECUTE FUNCTION game_character_reject_truncate();

DO $migration$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_item_location_exclusive(uuid)'::regprocedure) INTO body;
    IF (length(body)-length(replace(body,'UNION ALL SELECT 10 AS kind FROM game_bazaar_item_locations WHERE item_instance_id=p_item','')))
        <> length('UNION ALL SELECT 10 AS kind FROM game_bazaar_item_locations WHERE item_instance_id=p_item')
        OR (length(body)-length(replace(body,'UNION ALL SELECT 1 FROM game_bazaar_item_locations WHERE item_instance_id=p_item','')))
        <> length('UNION ALL SELECT 1 FROM game_bazaar_item_locations WHERE item_instance_id=p_item')
    THEN RAISE EXCEPTION 'GPO-9 item location proof changed'; END IF;
    body:=replace(body,
        'UNION ALL SELECT 10 AS kind FROM game_bazaar_item_locations WHERE item_instance_id=p_item',
        E'UNION ALL SELECT 10 AS kind FROM game_bazaar_item_locations WHERE item_instance_id=p_item\n      UNION ALL SELECT 11 AS kind FROM game_admin_item_confiscations WHERE item_instance_id=p_item');
    body:=replace(body,
        'UNION ALL SELECT 1 FROM game_bazaar_item_locations WHERE item_instance_id=p_item',
        E'UNION ALL SELECT 1 FROM game_bazaar_item_locations WHERE item_instance_id=p_item\n            UNION ALL SELECT 1 FROM game_admin_item_confiscations WHERE item_instance_id=p_item');
    EXECUTE body;

    SELECT pg_get_functiondef('game_item_container_entry_removal_proven()'::regprocedure) INTO body;
    IF regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i')=0 THEN
        RAISE EXCEPTION 'GPO-9 backpack removal proof changed';
    END IF;
    EXECUTE overlay(body PLACING $arm$BEGIN
        IF TG_OP='DELETE' AND EXISTS(
            SELECT 1 FROM game_admin_item_confiscations c
             WHERE c.item_instance_id=OLD.item_instance_id
               AND c.created_xact_id=pg_current_xact_id() AND c.prior_custody=to_jsonb(OLD)
        ) THEN RETURN NULL; END IF;
    $arm$ FROM regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i') FOR 5);
END $migration$;

CREATE FUNCTION game_admin_item_effect_committed(
    p_issuer TEXT,p_operation UUID,p_binding TEXT,p_item UUID
) RETURNS BOOLEAN LANGUAGE sql VOLATILE STRICT SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS(
        SELECT 1 FROM admin_effect_commands command
          JOIN admin_effect_attempts attempt USING(operation_id)
          JOIN admin_effect_authorization_audit authority USING(request_id,operation_id)
         WHERE command.operation_id=p_operation AND command.issuer=p_issuer
           AND command.intent_digest=p_binding AND attempt.state='committed'
           AND authority.checked_xact=pg_current_xact_id()
           AND attempt.receipt #>> '{result,result,item_instance_id}'=p_item::text
           AND nullif(attempt.receipt->>'ledger_id','') IS NOT NULL
    )
$$;
REVOKE ALL ON FUNCTION game_admin_item_effect_committed(TEXT,UUID,TEXT,UUID) FROM PUBLIC;

CREATE FUNCTION game_admin_item_confiscation_complete() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT game_admin_item_effect_committed(NEW.issuer,NEW.operation_id,NEW.intent_digest,NEW.item_instance_id)
       OR EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=NEW.item_instance_id)
       OR NOT EXISTS(SELECT 1 FROM game_item_instances WHERE item_instance_id=NEW.item_instance_id
                     AND world_id=NEW.world_id AND lifecycle=1 AND state_revision=NEW.prior_revision)
    THEN RAISE EXCEPTION 'GPO-9 confiscation requires an exact source removal' USING ERRCODE='23514'; END IF;
    PERFORM game_item_location_exclusive(NEW.item_instance_id);
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_admin_item_confiscation_complete AFTER INSERT
    ON game_admin_item_confiscations DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_item_confiscation_complete();

CREATE FUNCTION game_admin_confiscated_item_frozen() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF (TG_OP<>'INSERT' AND EXISTS(SELECT 1 FROM game_admin_item_confiscations WHERE item_instance_id=OLD.item_instance_id))
        OR (TG_OP<>'DELETE' AND EXISTS(SELECT 1 FROM game_admin_item_confiscations WHERE item_instance_id=NEW.item_instance_id))
    THEN RAISE EXCEPTION 'GPO-9 confiscation preserves frozen item state' USING ERRCODE='23514'; END IF;
    IF TG_OP='DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
DO $migration$
DECLARE relation TEXT;
BEGIN
    FOREACH relation IN ARRAY ARRAY[
        'game_item_bindings','game_item_fluid_states','game_item_imbuements','game_item_instances',
        'game_item_keys','game_item_text_revisions','game_item_texts','game_item_tiers','game_item_timed_states'
    ] LOOP
        EXECUTE format('CREATE TRIGGER game_admin_confiscated_item_frozen BEFORE INSERT OR UPDATE OR DELETE ON %I FOR EACH ROW EXECUTE FUNCTION game_admin_confiscated_item_frozen()',relation);
    END LOOP;
END $migration$;

CREATE FUNCTION game_admin_confiscated_container_frozen() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF EXISTS(SELECT 1 FROM game_admin_item_confiscations WHERE item_instance_id=NEW.parent_item_instance_id)
    THEN RAISE EXCEPTION 'GPO-9 confiscated containers cannot gain contents' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END $$;
DO $migration$
DECLARE relation TEXT;
BEGIN
    FOREACH relation IN ARRAY ARRAY[
        'game_item_container_entries','game_item_corpse_container_entries','game_item_nested_entries'
    ] LOOP
        EXECUTE format('CREATE TRIGGER game_admin_confiscated_container_frozen BEFORE INSERT OR UPDATE ON %I FOR EACH ROW EXECUTE FUNCTION game_admin_confiscated_container_frozen()',relation);
    END LOOP;
END $migration$;
REVOKE ALL ON FUNCTION game_admin_item_confiscation_complete(),
    game_admin_confiscated_item_frozen(), game_admin_confiscated_container_frozen() FROM PUBLIC;

-- Called only through the fenced dispatch function in the deciding transaction.
CREATE FUNCTION game_admin_item_confiscate_effect(
    p_issuer TEXT,p_operation UUID,p_intent TEXT,p_line UUID,p_account UUID,p_character UUID,p_world UUID,
    p_lease NUMERIC,p_item UUID,p_parent UUID,p_placement UUID,p_revision NUMERIC,p_quantity BIGINT,
    p_definition TEXT,p_definition_revision TEXT,p_mint UUID,p_expires TIMESTAMPTZ
) RETURNS TEXT LANGUAGE plpgsql STRICT SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    instance game_item_instances%ROWTYPE;
    entry game_item_container_entries%ROWTYPE;
BEGIN
    IF clock_timestamp()>=p_expires THEN RETURN 'ADM_EXPIRED'; END IF;

    -- Admission, logout and reconnect writers use these relations in this order.
    LOCK TABLE game_durability_admission_account_guards,
               game_durability_admission_character_guards,
               game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT;
    IF NOT EXISTS (
        SELECT 1 FROM game_character_roots r
          WHERE r.character_id=p_character AND r.world_id=p_world
            AND r.account_id=p_account AND r.lifecycle=1 FOR UPDATE
    ) THEN RETURN 'ADM_TARGET_NOT_FOUND'; END IF;
    IF NOT EXISTS (
        SELECT 1 FROM game_durability_admission_character_guards c
          WHERE c.character_id=p_character AND c.account_id=p_account AND c.world_id=p_world
            AND c.lease_generation=p_lease AND c.holder_game_session_id IS NULL
    ) OR EXISTS (
        SELECT 1 FROM game_durability_reconnect_sessions s
          WHERE s.character_id=p_character AND s.session_state IN (1,2)
    ) THEN RETURN 'ADM_PREVIEW_STALE'; END IF;

    SELECT * INTO instance FROM game_item_instances i WHERE i.item_instance_id=p_item FOR UPDATE;
    IF NOT FOUND OR instance.world_id<>p_world OR instance.lifecycle<>1 THEN
        RETURN 'ITEM_CUSTODY_MISMATCH';
    END IF;
    IF EXISTS (
        SELECT 1 FROM game_bazaar_item_locations l JOIN game_bazaar_escrows e USING (escrow_id)
          WHERE l.item_instance_id=p_item AND e.seller_character_id=p_character
            AND e.seller_account_id=p_account AND e.world_id=p_world
    ) THEN RETURN 'ITEM_HELD_IN_ESCROW'; END IF;
    SELECT * INTO entry FROM game_item_container_entries e
      WHERE e.item_instance_id=p_item AND e.character_id=p_character AND e.world_id=p_world
      FOR UPDATE;
    IF NOT FOUND OR entry.parent_item_instance_id<>p_parent
       OR entry.placed_transaction_id<>p_placement
       OR NOT EXISTS(
          SELECT 1 FROM game_item_container_slots s
            WHERE s.character_id=p_character AND s.world_id=p_world AND s.item_instance_id=p_parent
       )
       OR EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.parent_item_instance_id=p_item)
       OR EXISTS(SELECT 1 FROM game_item_corpse_container_entries e WHERE e.parent_item_instance_id=p_item)
       OR EXISTS(SELECT 1 FROM game_item_nested_entries e WHERE e.parent_item_instance_id=p_item)
    THEN RETURN 'ITEM_CUSTODY_MISMATCH'; END IF;
    IF instance.state_revision<>p_revision OR instance.quantity<>p_quantity THEN
        RETURN 'ADM_PREVIEW_STALE';
    END IF;
    IF p_quantity NOT BETWEEN 1 AND 100 OR p_revision NOT BETWEEN 1 AND 18446744073709551614
    THEN RETURN 'ADM_LIMIT_EXCEEDED'; END IF;
    IF instance.definition_family NOT IN ('Item','item')
       OR (instance.definition_production_key,instance.definition_revision_ref)
          IS DISTINCT FROM (p_definition,p_definition_revision)
    THEN RETURN 'INVALID_ITEM_DEFINITION'; END IF;
    IF instance.minted_transaction_id IS DISTINCT FROM p_mint THEN RETURN 'PROVENANCE_UNVERIFIED'; END IF;
    IF EXISTS(SELECT 1 FROM game_admin_item_confiscations WHERE issuer=p_issuer AND line_id=p_line)
    THEN RETURN 'CORRECTION_ALREADY_APPLIED'; END IF;
    IF clock_timestamp()>=p_expires THEN RETURN 'ADM_EXPIRED'; END IF;

    INSERT INTO game_admin_item_confiscations(
        item_instance_id,issuer,operation_id,intent_digest,line_id,account_id,character_id,world_id,
        lease_generation,prior_custody,prior_revision
    ) VALUES (p_item,p_issuer,p_operation,p_intent,p_line,p_account,p_character,p_world,p_lease,to_jsonb(entry),p_revision);
    DELETE FROM game_item_container_entries WHERE item_instance_id=p_item;
    RETURN (p_revision+1)::TEXT;
END $$;
REVOKE ALL ON FUNCTION game_admin_item_confiscate_effect(TEXT,UUID,TEXT,UUID,UUID,UUID,UUID,
    NUMERIC,UUID,UUID,UUID,NUMERIC,BIGINT,TEXT,TEXT,UUID,TIMESTAMPTZ)
    FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
DO $migration$
DECLARE signature TEXT;
BEGIN
    FOREACH signature IN ARRAY ARRAY[
        'game_admin_item_confiscation_complete()',
        'game_admin_item_effect_committed(text,uuid,text,uuid)',
        'game_admin_confiscated_item_frozen()',
        'game_admin_confiscated_container_frozen()',
        'game_admin_item_confiscate_effect(text,uuid,text,uuid,uuid,uuid,uuid,numeric,uuid,uuid,uuid,numeric,bigint,text,text,uuid,timestamptz)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
    END LOOP;
END $migration$;

-- A Game operator may acknowledge a completed native loss occurrence. The
-- immutable retirement transaction is the loss ID, so aliases and new cases
-- resolve to the same allowance. Ordinary death creates no allowance.
CREATE TABLE game_admin_item_losses (
    loss_id UUID PRIMARY KEY REFERENCES game_item_decay_retire_receipts(transaction_id),
    source_item_id UUID NOT NULL UNIQUE REFERENCES game_item_instances(item_instance_id),
    death_occurrence_id UUID NOT NULL REFERENCES game_character_death_receipts(death_occurrence_id),
    account_id UUID NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    world_id UUID NOT NULL,
    definition_family TEXT NOT NULL CHECK (definition_family IN ('Item','item')),
    definition_key TEXT NOT NULL,
    definition_revision TEXT NOT NULL,
    content_digest BYTEA NOT NULL CHECK (octet_length(content_digest)=32),
    maximum BIGINT NOT NULL CHECK (maximum BETWEEN 1 AND 100),
    remaining BIGINT NOT NULL CHECK (remaining BETWEEN 0 AND maximum),
    revision BIGINT NOT NULL DEFAULT 1 CHECK (revision BETWEEN 1 AND 101)
);
CREATE INDEX game_admin_item_losses_character ON game_admin_item_losses(character_id);
CREATE INDEX game_admin_item_losses_death ON game_admin_item_losses(death_occurrence_id);
REVOKE ALL ON game_admin_item_losses FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT SELECT ON game_admin_item_losses TO oteryn_game_runtime;
CREATE TRIGGER game_admin_item_loss_no_truncate BEFORE TRUNCATE
    ON game_admin_item_losses FOR EACH STATEMENT EXECUTE FUNCTION game_character_reject_truncate();

CREATE FUNCTION game_admin_register_item_loss(
    p_loss UUID,p_account UUID,p_maximum BIGINT,p_content BYTEA
) RETURNS BOOLEAN LANGUAGE plpgsql STRICT SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    INSERT INTO game_admin_item_losses(
        loss_id,source_item_id,death_occurrence_id,account_id,character_id,world_id,
        definition_family,definition_key,definition_revision,content_digest,maximum,remaining
    )
    SELECT r.transaction_id,i.item_instance_id,d.death_occurrence_id,c.account_id,c.character_id,c.world_id,
           i.definition_family,i.definition_production_key,i.definition_revision_ref,p_content,
           p_maximum,p_maximum
      FROM game_item_decay_retire_receipts r
      JOIN game_player_death_retirement_edges e USING(item_instance_id)
      JOIN game_player_death_item_records d ON d.transaction_id=e.death_transaction_id
      JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
      JOIN game_character_roots c ON c.character_id=d.character_id AND c.world_id=d.world_id
     WHERE r.transaction_id=p_loss AND c.account_id=p_account AND c.lifecycle=1
       AND r.cause_kind IN ('WORLD_RESET','ACTIVITY_RETIREMENT') AND r.created_xact_id=e.created_xact_id
       AND i.world_id=r.world_id AND i.lifecycle=2 AND i.last_transaction_id=r.transaction_id
       AND i.definition_family IN ('Item','item') AND p_maximum BETWEEN 1 AND least(100,r.quantity_before)
       AND NOT EXISTS(SELECT 1 FROM game_item_bindings WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_fluid_states WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_keys WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_texts WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_text_revisions WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_tiers WHERE item_instance_id=i.item_instance_id)
       AND NOT EXISTS(SELECT 1 FROM game_item_timed_states WHERE item_instance_id=i.item_instance_id)
    ON CONFLICT DO NOTHING;
    RETURN FOUND;
END $$;
REVOKE ALL ON FUNCTION game_admin_register_item_loss(UUID,UUID,BIGINT,BYTEA)
    FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;

CREATE TABLE game_admin_item_compensation_grants (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances(item_instance_id) DEFERRABLE INITIALLY DEFERRED,
    mint_id UUID NOT NULL UNIQUE,
    issuer TEXT NOT NULL CHECK (octet_length(issuer) BETWEEN 1 AND 256),
    operation_id UUID NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    intent_digest TEXT NOT NULL CHECK (octet_length(intent_digest)=43),
    line_id UUID NOT NULL CHECK (game_character_is_uuid_v7(line_id)),
    loss_id UUID NOT NULL REFERENCES game_admin_item_losses(loss_id),
    quantity BIGINT NOT NULL CHECK (quantity BETWEEN 1 AND 100),
    previous_remaining BIGINT NOT NULL CHECK (previous_remaining BETWEEN quantity AND 100),
    previous_revision BIGINT NOT NULL CHECK (previous_revision BETWEEN 1 AND 100),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE(issuer,operation_id),
    UNIQUE(issuer,line_id),
    UNIQUE(loss_id,created_xact_id)
);
REVOKE ALL ON game_admin_item_compensation_grants FROM PUBLIC, oteryn_game_runtime, oteryn_game_control;
GRANT SELECT ON game_admin_item_compensation_grants TO oteryn_game_runtime;
CREATE TRIGGER game_admin_compensation_grant_immutable BEFORE UPDATE OR DELETE
    ON game_admin_item_compensation_grants FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_admin_compensation_grant_no_truncate BEFORE TRUNCATE
    ON game_admin_item_compensation_grants FOR EACH STATEMENT EXECUTE FUNCTION game_character_reject_truncate();

INSERT INTO game_character_inbox_cause_kinds VALUES ('ADMIN_COMPENSATION');

CREATE FUNCTION game_admin_compensation_delivery_proven() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NEW.cause_kind='ADMIN_COMPENSATION' AND NOT EXISTS(
        SELECT 1 FROM game_admin_item_compensation_grants g JOIN game_admin_item_losses l USING(loss_id)
          WHERE g.item_instance_id=NEW.item_instance_id AND g.mint_id::text=NEW.cause_ref
            AND g.created_xact_id=pg_current_xact_id()
            AND l.character_id=NEW.character_id AND l.world_id=NEW.world_id
    ) THEN RAISE EXCEPTION 'GPO-9 Inbox placement requires the exact approved grant' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER game_admin_compensation_delivery_proven BEFORE INSERT
    ON game_character_inbox_deliveries FOR EACH ROW EXECUTE FUNCTION game_admin_compensation_delivery_proven();

CREATE FUNCTION game_admin_item_compensation_complete() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT game_admin_item_effect_committed(NEW.issuer,NEW.operation_id,NEW.intent_digest,NEW.item_instance_id)
       OR NOT EXISTS(
        SELECT 1 FROM game_admin_item_losses l
          JOIN game_item_instances i ON i.item_instance_id=NEW.item_instance_id
          JOIN game_item_character_inbox_locations b USING(item_instance_id)
          JOIN game_character_inbox_deliveries d
            ON (d.item_instance_id,d.character_id,d.world_id,d.ordinal)=(b.item_instance_id,b.character_id,b.world_id,b.ordinal)
         WHERE l.loss_id=NEW.loss_id AND i.lifecycle=1 AND i.quantity=NEW.quantity AND i.state_revision=1
           AND i.minted_transaction_id=NEW.mint_id AND i.world_id=l.world_id
           AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
               =(l.definition_family,l.definition_key,l.definition_revision)
           AND d.cause_ref=NEW.mint_id::text AND d.cause_kind='ADMIN_COMPENSATION'
           AND d.character_id=l.character_id AND d.world_id=l.world_id
           AND d.created_xact_id=NEW.created_xact_id AND NEW.created_xact_id=pg_current_xact_id()
           AND l.revision=NEW.previous_revision+1 AND l.remaining=NEW.previous_remaining-NEW.quantity
    ) THEN RAISE EXCEPTION 'GPO-9 compensation requires the exact Inbox grant and loss debit' USING ERRCODE='23514'; END IF;
    PERFORM game_item_location_exclusive(NEW.item_instance_id);
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_admin_item_compensation_complete AFTER INSERT
    ON game_admin_item_compensation_grants DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_item_compensation_complete();

DO $migration$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_item_mint_consistency_guard()'::regprocedure) INTO body;
    IF regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i')=0 THEN RAISE EXCEPTION 'GPO-9 mint proof changed'; END IF;
    EXECUTE overlay(body PLACING $arm$BEGIN
        IF EXISTS(SELECT 1 FROM game_admin_item_compensation_grants g
                   WHERE g.item_instance_id=NEW.item_instance_id
                     AND g.mint_id=NEW.minted_transaction_id AND g.created_xact_id=pg_current_xact_id()) THEN
            RETURN NULL;
        END IF;
    $arm$ FROM regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i') FOR 5);
END $migration$;
REVOKE ALL ON FUNCTION game_admin_compensation_delivery_proven(),
    game_admin_item_compensation_complete() FROM PUBLIC;

CREATE FUNCTION game_admin_compensation_loss_debit() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF TG_OP='UPDATE' AND NEW.revision=OLD.revision+1
       AND (to_jsonb(NEW)-ARRAY['remaining','revision'])=(to_jsonb(OLD)-ARRAY['remaining','revision'])
       AND EXISTS(
           SELECT 1 FROM game_admin_item_compensation_grants g
             WHERE g.loss_id=OLD.loss_id AND g.created_xact_id=pg_current_xact_id()
               AND g.previous_revision=OLD.revision AND g.previous_remaining=OLD.remaining
               AND NEW.remaining=OLD.remaining-g.quantity
       ) THEN RETURN NEW; END IF;
    RAISE EXCEPTION 'GPO-9 loss allowance only admits a proved monotonic debit' USING ERRCODE='23514';
END $$;
CREATE TRIGGER game_admin_compensation_loss_debit BEFORE UPDATE OR DELETE
    ON game_admin_item_losses FOR EACH ROW EXECUTE FUNCTION game_admin_compensation_loss_debit();

CREATE FUNCTION game_admin_compensation_inbox_revision(
    p_account UUID,p_character UUID,p_world UUID,p_character_revision NUMERIC,
    p_committed NUMERIC,p_reserved BIGINT,p_next NUMERIC
) RETURNS TEXT LANGUAGE sql IMMUTABLE STRICT SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT encode(sha256(convert_to(jsonb_build_array('character.item.compensation.inbox.v1',
        p_account,p_character,p_world,p_character_revision,p_committed,p_reserved,p_next)::text,'UTF8')),'hex')
$$;

CREATE FUNCTION game_admin_compensation_definition_current(p_world UUID,p_content BYTEA)
RETURNS BOOLEAN LANGUAGE sql STABLE STRICT SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT count(*) BETWEEN 1 AND 256 AND coalesce(bool_and(server_artifact_digest=p_content),false)
      FROM (
        SELECT a.server_artifact_digest FROM game_content_activations a
         WHERE a.world_id=p_world AND NOT EXISTS(
           SELECT 1 FROM game_content_activations newer WHERE newer.world_id=a.world_id
             AND newer.channel_id=a.channel_id AND newer.activation_sequence>a.activation_sequence
         )
         ORDER BY a.channel_id LIMIT 257
      ) active
$$;

-- The caller holds the shared effect authorization in the enclosing ledger
-- transaction. This function owns the Game-side loss debit and Inbox grant.
CREATE FUNCTION game_admin_item_compensate_effect(
    p_issuer TEXT,p_operation UUID,p_intent TEXT,p_line UUID,p_account UUID,p_character UUID,p_world UUID,
    p_lease NUMERIC,p_loss UUID,p_loss_revision BIGINT,p_inventory_revision TEXT,p_quantity BIGINT,p_risk TEXT,
    p_definition TEXT,p_definition_revision TEXT,p_provenance UUID,p_expires TIMESTAMPTZ
) RETURNS JSONB LANGUAGE plpgsql STRICT SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    loss game_admin_item_losses%ROWTYPE;
    inbox game_character_inbox_counters%ROWTYPE;
    actor_revision NUMERIC;
    new_item UUID;
    mint UUID;
    resulting_ordinal NUMERIC;
BEGIN
    IF clock_timestamp()>=p_expires THEN RETURN jsonb_build_object('error','ADM_EXPIRED'); END IF;
    IF p_quantity NOT BETWEEN 1 AND 100 THEN RETURN jsonb_build_object('error','QUANTITY_LIMIT'); END IF;
    IF p_risk NOT IN ('R3','R4') OR (p_quantity>20 AND p_risk<>'R4')
    THEN RETURN jsonb_build_object('error','ADM_RISK_CLASS_MISMATCH'); END IF;

    LOCK TABLE game_durability_admission_account_guards,
               game_durability_admission_character_guards,
               game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT;
    SELECT character_revision INTO actor_revision FROM game_character_roots
      WHERE character_id=p_character AND world_id=p_world AND account_id=p_account AND lifecycle=1 FOR UPDATE;
    IF NOT FOUND THEN RETURN jsonb_build_object('error','ADM_TARGET_NOT_FOUND'); END IF;
    IF NOT EXISTS(
        SELECT 1 FROM game_durability_admission_character_guards c
          WHERE c.character_id=p_character AND c.account_id=p_account AND c.world_id=p_world
            AND c.lease_generation=p_lease AND c.holder_game_session_id IS NULL
    ) OR EXISTS(
        SELECT 1 FROM game_durability_reconnect_sessions s
          WHERE s.character_id=p_character AND s.session_state IN (1,2)
    ) THEN RETURN jsonb_build_object('error','ADM_PREVIEW_STALE'); END IF;

    SELECT * INTO loss FROM game_admin_item_losses WHERE loss_id=p_loss FOR UPDATE;
    IF NOT FOUND OR (loss.account_id,loss.character_id,loss.world_id)<>(p_account,p_character,p_world)
       OR loss.source_item_id<>p_provenance
    THEN RETURN jsonb_build_object('error','PROVENANCE_UNVERIFIED'); END IF;
    IF loss.revision<>p_loss_revision THEN RETURN jsonb_build_object('error','ADM_PREVIEW_STALE'); END IF;
    IF loss.remaining<p_quantity THEN RETURN jsonb_build_object('error','LOSS_ALLOWANCE_EXCEEDED'); END IF;
    IF (loss.definition_key,loss.definition_revision)<>(p_definition,p_definition_revision)
    THEN RETURN jsonb_build_object('error','INVALID_ITEM_DEFINITION'); END IF;

    -- Freeze activation issuances while checking the curated exact definition
    -- snapshot across every configured Channel of the World.
    LOCK TABLE game_content_activations IN SHARE MODE NOWAIT;
    IF NOT game_admin_compensation_definition_current(p_world,loss.content_digest)
    THEN RETURN jsonb_build_object('error','INVALID_ITEM_DEFINITION'); END IF;

    SELECT * INTO inbox FROM game_character_inbox_counters WHERE character_id=p_character FOR UPDATE;
    IF game_admin_compensation_inbox_revision(p_account,p_character,p_world,actor_revision,
        coalesce(inbox.committed,0),coalesce(inbox.market_reserved,0),coalesce(inbox.next_ordinal,1))
        <>p_inventory_revision
    THEN RETURN jsonb_build_object('error','ADM_PREVIEW_STALE'); END IF;
    IF coalesce(inbox.committed,0)+coalesce(inbox.market_reserved,0)>=10000
    THEN RETURN jsonb_build_object('error','INVENTORY_CAPACITY'); END IF;
    IF clock_timestamp()>=p_expires THEN RETURN jsonb_build_object('error','ADM_EXPIRED'); END IF;

    IF EXISTS(SELECT 1 FROM game_admin_item_compensation_grants WHERE issuer=p_issuer AND line_id=p_line)
    THEN RETURN jsonb_build_object('error','CORRECTION_ALREADY_APPLIED'); END IF;

    new_item:=uuidv7();
    mint:=uuidv7();
    INSERT INTO game_admin_item_compensation_grants(
        item_instance_id,mint_id,issuer,operation_id,intent_digest,line_id,loss_id,quantity,
        previous_remaining,previous_revision
    ) VALUES(new_item,mint,p_issuer,p_operation,p_intent,p_line,p_loss,p_quantity,loss.remaining,loss.revision);
    UPDATE game_admin_item_losses SET remaining=remaining-p_quantity,revision=revision+1 WHERE loss_id=p_loss;
    INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,
        definition_revision_ref,quantity,lifecycle,minted_transaction_id,last_transaction_id,state_revision)
    VALUES(new_item,p_world,loss.definition_family,loss.definition_key,loss.definition_revision,p_quantity,1,mint,NULL,1);
    SELECT ordinal INTO STRICT resulting_ordinal FROM game_character_inbox_deliver(
        new_item,p_character,p_world,'ADMIN_COMPENSATION',mint::TEXT
    );
    RETURN jsonb_build_object('item_instance_id',new_item,'quantity',p_quantity,
        'inventory_revision',game_admin_compensation_inbox_revision(p_account,p_character,p_world,actor_revision,
            coalesce(inbox.committed,0)+1,coalesce(inbox.market_reserved,0),resulting_ordinal+1),
        'custody_revision','1','loss_revision',(loss.revision+1)::TEXT,
        'remaining_quantity',loss.remaining-p_quantity);
END $$;
REVOKE ALL ON FUNCTION game_admin_compensation_loss_debit(),
    game_admin_item_compensate_effect(TEXT,UUID,TEXT,UUID,UUID,UUID,UUID,NUMERIC,UUID,BIGINT,TEXT,BIGINT,TEXT,TEXT,TEXT,UUID,TIMESTAMPTZ)
    FROM PUBLIC,oteryn_game_runtime,oteryn_game_control;

DO $migration$
DECLARE signature TEXT;
BEGIN
    FOREACH signature IN ARRAY ARRAY[
        'game_admin_register_item_loss(uuid,uuid,bigint,bytea)',
        'game_admin_compensation_definition_current(uuid,bytea)',
        'game_admin_compensation_delivery_proven()',
        'game_admin_item_compensation_complete()',
        'game_admin_compensation_loss_debit()',
        'game_admin_item_compensate_effect(text,uuid,text,uuid,uuid,uuid,uuid,numeric,uuid,bigint,text,bigint,text,text,text,uuid,timestamptz)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
    END LOOP;
END $migration$;
REVOKE ALL ON FUNCTION game_admin_compensation_definition_current(UUID,BYTEA),
    game_admin_compensation_inbox_revision(UUID,UUID,UUID,NUMERIC,NUMERIC,BIGINT,NUMERIC) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_compensation_definition_current(UUID,BYTEA),
    game_admin_compensation_inbox_revision(UUID,UUID,UUID,NUMERIC,NUMERIC,BIGINT,NUMERIC) TO oteryn_game_runtime;

-- Runtime may use only the signed delivery recorded by the Game agent. Reuse
-- the shared owner-epoch and staff-grant fence inside the privileged call.
CREATE FUNCTION game_admin_item_delivery_context(
    p_request JSONB,p_agent TEXT,p_operation TEXT,p_permission TEXT
) RETURNS TABLE (status TEXT,issuer TEXT,intent_digest TEXT)
LANGUAGE plpgsql STRICT SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    verdict TEXT;
BEGIN
    IF p_request->>'operation'<>p_operation OR p_request->>'operation_version'<>'1'
       OR p_request->>'dry_run' IS DISTINCT FROM 'false'
       OR p_request #>> '{actor,permission}' IS DISTINCT FROM p_permission
       OR (p_operation='character.item.confiscate' AND p_request->>'risk_class' IS DISTINCT FROM 'R4')
       OR nullif(btrim(p_request #>> '{reason,ticket_ref}'),'') IS NULL
       OR (p_request #>> '{actor,step_up_at}')::timestamptz IS NULL
       OR (p_request #>> '{actor,step_up_at}')::timestamptz < clock_timestamp()-interval '5 minutes'
       OR (p_request #>> '{actor,step_up_at}')::timestamptz > (p_request->>'issued_at')::timestamptz
    THEN RETURN QUERY SELECT 'ADM_FORBIDDEN',NULL::TEXT,NULL::TEXT; RETURN; END IF;
    verdict:=game_admin_lock_effect_attempt(p_request,p_agent);
    IF verdict<>'registered' THEN
        RETURN QUERY SELECT CASE verdict WHEN 'superseded' THEN 'ADM_AGENT_SUPERSEDED'
                            WHEN 'disabled' THEN 'ADM_FORBIDDEN' ELSE 'ADM_IDEMPOTENCY_CONFLICT' END,
                            NULL::TEXT,NULL::TEXT;
        RETURN;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM admin_effect_previews p JOIN admin_effect_attempts a USING(request_id)
          JOIN admin_effect_commands preview_command ON preview_command.operation_id=a.operation_id
          JOIN admin_effect_commands execution ON execution.operation_id=(p_request->>'admin_operation_id')::uuid
          WHERE p.preview_digest=p_request #>> '{params,preview_digest}'
            AND p.valid_until>clock_timestamp() AND a.state='committed'
            AND preview_command.issuer=execution.issuer
            AND a.envelope->>'dry_run'='true'
            AND a.envelope->'operation'=p_request->'operation'
            AND a.envelope->'operation_version'=p_request->'operation_version'
            AND a.envelope->'risk_class'=p_request->'risk_class'
            AND a.envelope #> '{actor,admin_id}'=p_request #> '{actor,admin_id}'
            AND a.envelope #> '{actor,permission}'=p_request #> '{actor,permission}'
            AND a.envelope->'reason'=p_request->'reason'
            AND a.envelope->'target'=p_request->'target'
            AND a.envelope->'params'=(p_request->'params')-'preview_digest'
    ) THEN RETURN QUERY SELECT 'ADM_PREVIEW_STALE',NULL::TEXT,NULL::TEXT; RETURN; END IF;
    verdict:=game_admin_authorize_effect(p_request,jsonb_build_array(p_request->'target'),true);
    IF verdict<>'authorized' THEN
        RETURN QUERY SELECT CASE verdict WHEN 'expired' THEN 'ADM_EXPIRED' ELSE 'ADM_FORBIDDEN' END,
                            NULL::TEXT,NULL::TEXT;
        RETURN;
    END IF;
    RETURN QUERY SELECT 'authorized',c.issuer,c.intent_digest
      FROM admin_effect_commands c WHERE c.operation_id=(p_request->>'admin_operation_id')::uuid;
END $$;
REVOKE ALL ON FUNCTION game_admin_item_delivery_context(JSONB,TEXT,TEXT,TEXT) FROM PUBLIC;

CREATE FUNCTION game_admin_dispatch_confiscation(
    p_request JSONB,p_agent TEXT,p_parent UUID,p_placement UUID,p_lease NUMERIC
) RETURNS TEXT LANGUAGE plpgsql STRICT SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    context RECORD;
    p JSONB:=p_request->'params';
    t JSONB:=p_request->'target';
BEGIN
    SELECT * INTO STRICT context FROM game_admin_item_delivery_context(
        p_request,p_agent,'character.item.confiscate','game.player.item.confiscate');
    IF context.status<>'authorized' THEN RETURN context.status; END IF;
    RETURN game_admin_item_confiscate_effect(
        context.issuer,(p_request->>'admin_operation_id')::uuid,context.intent_digest,
        (p->>'line_id')::uuid,(t->>'account_ref')::uuid,(t->>'character_id')::uuid,(t->>'world_id')::uuid,
        p_lease,(p->>'item_instance_id')::uuid,p_parent,p_placement,(p->>'expected_custody_revision')::numeric,
        (p->>'quantity')::bigint,p->>'item_definition_key',p->>'definition_revision',
        (p->>'provenance_ref')::uuid,(p_request->>'expires_at')::timestamptz);
END $$;

CREATE FUNCTION game_admin_dispatch_compensation(p_request JSONB,p_agent TEXT,p_lease NUMERIC)
RETURNS JSONB LANGUAGE plpgsql STRICT SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    context RECORD;
    p JSONB:=p_request->'params';
    t JSONB:=p_request->'target';
BEGIN
    SELECT * INTO STRICT context FROM game_admin_item_delivery_context(
        p_request,p_agent,'character.item.compensate','game.player.item.compensate');
    IF context.status<>'authorized' THEN RETURN jsonb_build_object('error',context.status); END IF;
    RETURN game_admin_item_compensate_effect(
        context.issuer,(p_request->>'admin_operation_id')::uuid,context.intent_digest,
        (p->>'line_id')::uuid,(t->>'account_ref')::uuid,(t->>'character_id')::uuid,(t->>'world_id')::uuid,
        p_lease,(p->>'loss_id')::uuid,(p->>'expected_loss_revision')::bigint,p->>'expected_inventory_revision',
        (p->>'quantity')::bigint,p_request->>'risk_class',p->>'item_definition_key',p->>'definition_revision',
        (p->>'provenance_ref')::uuid,(p_request->>'expires_at')::timestamptz);
END $$;
REVOKE ALL ON FUNCTION game_admin_dispatch_confiscation(JSONB,TEXT,UUID,UUID,NUMERIC),
    game_admin_dispatch_compensation(JSONB,TEXT,NUMERIC) FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_admin_dispatch_confiscation(JSONB,TEXT,UUID,UUID,NUMERIC),
    game_admin_dispatch_compensation(JSONB,TEXT,NUMERIC) TO oteryn_game_runtime;

-- Register the item owners' terminal domain refusals in the shared close
-- policy. All other operations retain their original close rules.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_admin_reconcile_effect_ledger(text,uuid,text,uuid,text,bigint,text)'::regprocedure);
    anchor TEXT := $old$ELSIF attempt.agent_id IS DISTINCT FROM p_agent OR p_close_reason NOT IN (
            'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
            'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
        ) THEN$old$;
BEGIN
    IF length(body)-length(replace(body,anchor,''))<>length(anchor) THEN
        RAISE EXCEPTION 'GPO-9 terminal refusal registration anchor changed';
    END IF;
    EXECUTE replace(body,anchor,$new$ELSIF attempt.agent_id IS DISTINCT FROM p_agent OR (
            p_close_reason NOT IN (
                'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
                'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
            ) AND NOT (
                attempt.envelope->>'operation' IN ('character.item.compensate','character.item.confiscate')
                AND p_close_reason IN (
                    'ADM_LIMIT_EXCEEDED','CORRECTION_ALREADY_APPLIED','INVALID_ITEM_DEFINITION',
                    'INVENTORY_CAPACITY','ITEM_CUSTODY_MISMATCH','ITEM_HELD_IN_ESCROW',
                    'LOSS_ALLOWANCE_EXCEEDED','PROVENANCE_UNVERIFIED','QUANTITY_LIMIT'
                )
            )
        ) THEN$new$);
END $migration$;

-- The ADM read role can resolve one exact offline candidate under the signed
-- account, character and World. The internal revision input never returns
-- from the agent to the panel.
CREATE FUNCTION game_admin_read_item_candidate(p_target JSONB,p_kind TEXT,p_id UUID)
RETURNS JSONB LANGUAGE plpgsql STABLE STRICT SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    account UUID:=(p_target->>'account_ref')::uuid;
    target_character UUID:=(p_target->>'character_id')::uuid;
    world UUID:=(p_target->>'world_id')::uuid;
    root game_character_roots%ROWTYPE;
    inbox game_character_inbox_counters%ROWTYPE;
    loss game_admin_item_losses%ROWTYPE;
    bag RECORD;
    inventory JSONB;
    entry JSONB;
BEGIN
    SELECT * INTO root FROM game_character_roots r
      WHERE r.character_id=target_character AND r.account_id=account AND r.world_id=world AND r.lifecycle=1;
    IF NOT FOUND THEN RETURN jsonb_build_object('error','ADM_TARGET_NOT_FOUND'); END IF;
    IF NOT EXISTS(
        SELECT 1 FROM game_durability_admission_character_guards g
          WHERE g.character_id=target_character AND g.account_id=account AND g.world_id=world
            AND g.holder_game_session_id IS NULL
    ) OR EXISTS(
        SELECT 1 FROM game_durability_reconnect_sessions s WHERE s.character_id=target_character AND s.session_state IN (1,2)
    ) THEN RETURN jsonb_build_object('error','ADM_PRECONDITION_FAILED'); END IF;

    IF p_kind='compensation' THEN
        SELECT * INTO loss FROM game_admin_item_losses l
          WHERE l.loss_id=p_id AND l.account_id=account AND l.character_id=target_character AND l.world_id=world;
        IF NOT FOUND THEN RETURN jsonb_build_object('error','PROVENANCE_UNVERIFIED'); END IF;
        SELECT * INTO inbox FROM game_character_inbox_counters c WHERE c.character_id=target_character;
        RETURN jsonb_build_object('kind','compensation','candidate',jsonb_build_object(
            'loss_id',p_id,'item_definition_key',loss.definition_key,'definition_revision',loss.definition_revision,
            'remaining_quantity',loss.remaining,'provenance_ref',loss.source_item_id,
            'expected_loss_revision',loss.revision::text,
            'expected_inventory_revision',game_admin_compensation_inbox_revision(account,target_character,world,root.character_revision,
                coalesce(inbox.committed,0),coalesce(inbox.market_reserved,0),coalesce(inbox.next_ordinal,1))));
    END IF;
    IF p_kind<>'confiscation' THEN RETURN jsonb_build_object('error','ADM_INVALID_PARAMS'); END IF;
    IF EXISTS(
        SELECT 1 FROM game_bazaar_item_locations l JOIN game_bazaar_escrows e USING(escrow_id)
          WHERE l.item_instance_id=p_id AND e.seller_character_id=target_character
            AND e.seller_account_id=account AND e.world_id=world
    ) THEN RETURN jsonb_build_object('error','ITEM_HELD_IN_ESCROW'); END IF;
    SELECT i.item_instance_id::text AS item,b.placed_transaction_id::text AS placement,
           i.state_revision::text AS revision INTO bag
      FROM game_item_container_slots b JOIN game_item_instances i USING(item_instance_id,world_id)
      WHERE b.character_id=target_character AND b.world_id=world AND i.lifecycle=1;
    IF NOT FOUND THEN RETURN jsonb_build_object('error','ITEM_CUSTODY_MISMATCH'); END IF;
    SELECT coalesce(jsonb_agg(c.entry ORDER BY c.ordinal),'[]'::JSONB) INTO inventory FROM (
        SELECT e.placement_ordinal AS ordinal, jsonb_build_object(
            'item',i.item_instance_id,'parent',e.parent_item_instance_id,'ordinal',e.placement_ordinal::text,
            'placement_transaction',e.placed_transaction_id,'definition_family',i.definition_family,
            'definition_key',i.definition_production_key,'definition_revision',i.definition_revision_ref,
            'provenance',i.minted_transaction_id,'quantity',i.quantity,'revision',i.state_revision::text,
            'lifecycle',i.lifecycle,
            'has_children',EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=i.item_instance_id)
                OR EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id)
                OR EXISTS(SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id=i.item_instance_id)
        ) AS entry
          FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id,world_id)
         WHERE e.character_id=target_character AND e.world_id=world AND e.parent_item_instance_id=bag.item::uuid
         ORDER BY e.placement_ordinal LIMIT 257
    ) c;
    IF jsonb_array_length(inventory)>256 THEN RETURN jsonb_build_object('error','ADM_LIMIT_EXCEEDED'); END IF;
    SELECT value INTO entry FROM jsonb_array_elements(inventory)
      WHERE value->>'item'=p_id::text AND value->>'lifecycle'='1' AND value->>'has_children'='false';
    IF NOT FOUND THEN RETURN jsonb_build_object('error','ITEM_CUSTODY_MISMATCH'); END IF;
    IF (entry->>'quantity')::BIGINT NOT BETWEEN 1 AND 100
    THEN RETURN jsonb_build_object('error','ADM_LIMIT_EXCEEDED'); END IF;
    RETURN jsonb_build_object('kind','confiscation','candidate',jsonb_build_object(
        'item_instance_id',p_id,'custody_location','character_backpack','item_definition_key',entry->'definition_key',
        'definition_revision',entry->'definition_revision','quantity',entry->'quantity','provenance_ref',entry->'provenance',
        'expected_custody_revision',entry->'revision'),
        'inventory_revision_input',jsonb_build_array('character.item.backpack.revision.v1',p_target,
            root.character_revision::text,bag.item,bag.placement,bag.revision,inventory));
END $$;
REVOKE ALL ON FUNCTION game_admin_read_item_candidate(JSONB,TEXT,UUID)
    FROM PUBLIC, oteryn_game_runtime, oteryn_game_admin_agent;
GRANT EXECUTE ON FUNCTION game_admin_read_item_candidate(JSONB,TEXT,UUID) TO oteryn_game_admin_read;
