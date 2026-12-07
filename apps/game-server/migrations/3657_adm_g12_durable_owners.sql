-- ADM-G12: the native Market owner can cancel an offer for a staff command.
-- Only the migration owner may invoke the staff entry point until an ADM
-- transaction can supply the GPO-0 authorization and revocation fence.
ALTER TABLE game_market_operations
    DROP CONSTRAINT game_market_operations_kind_check,
    ADD CONSTRAINT game_market_operations_kind_check CHECK (kind BETWEEN 1 AND 7);

CREATE FUNCTION game_market_settlement_payload(settlement game_market_settlements)
RETURNS jsonb
LANGUAGE sql STABLE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT (to_jsonb(settlement) - 'created_xact_id') ||
           CASE WHEN (settlement).kind = 3 AND (settlement).actor IS NULL
                THEN jsonb_build_object('source', 'ADMIN',
                                        'admin_operation_id', (settlement).transaction_id)
                ELSE '{}'::jsonb END
$$;
REVOKE ALL ON FUNCTION game_market_settlement_payload(game_market_settlements) FROM PUBLIC;

-- Derive the staff specialization from the installed writer, including custody
-- fixes from intervening migrations. The player and job entry point continues
-- to authorize exactly its original four modes.
DO $migration$
DECLARE
    writer text;
    proof text;
    patch record;
BEGIN
    SELECT prosrc INTO STRICT writer FROM pg_proc
    WHERE oid = 'game_market_write(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea)'::regprocedure;

    FOR patch IN SELECT * FROM (VALUES
        ($old$result BYTEA; buyer UUID; seller UUID; held BIGINT:=0; v_state SMALLINT; reservations BIGINT;$old$,
         $new$result BYTEA; buyer UUID; seller UUID; held BIGINT:=0; v_state SMALLINT; reservations BIGINT;
 staff_plan jsonb;$new$),
        ($old$IF k NOT IN(1,2,3,4) OR octet_length(binding)<>32$old$,
         $new$IF k IS DISTINCT FROM 7 OR octet_length(binding)<>32$new$),
        ($old$IF k=4 THEN
  IF c IS NOT NULL OR s IS NOT NULL$old$,
         $new$IF k=7 THEN
  v_occurrence:=decode('0103','hex')||uuid_send(t)||int8send(1);
 ELSIF k=4 THEN
  IF c IS NOT NULL OR s IS NOT NULL$new$),
        ($old$IF FOUND THEN
  IF previous.world_id<>w$old$,
         $new$IF FOUND THEN
  IF k=7 AND (staff_dry_run OR previous.world_id<>w OR previous.transaction_id<>t
              OR previous.kind<>k OR previous.request_binding<>binding
              OR previous.outcome<>(decode('01','hex')||uuid_send(o))) THEN
   RAISE EXCEPTION 'conflicting staff Market command' USING ERRCODE='OM903'; END IF;
  IF previous.world_id<>w$new$),
        ($old$END IF;
 IF k<>4 THEN$old$,
         $new$END IF;
 IF k=7 THEN
  IF clock_timestamp()>=staff_deadline THEN
   RAISE EXCEPTION 'staff Market window ended' USING ERRCODE='OM902'; END IF;
  -- Immutable offer identity selects the root. The locked book and offer are
  -- still re-read by the settlement path after this acquisition.
  PERFORM 1 FROM game_character_roots root JOIN game_market_offers offer
     ON root.character_id=offer.character_id AND root.world_id=offer.world_id
        AND root.account_id=offer.account_id
   WHERE offer.offer_id=o AND offer.world_id=w FOR NO KEY UPDATE OF root;
  IF NOT FOUND THEN RAISE EXCEPTION 'Market offer unavailable in World' USING ERRCODE='OM901'; END IF;
 ELSIF k<>4 THEN$new$),
        ($old$IF k IN(3,4) THEN$old$, $new$IF k IN(3,4,7) THEN$new$),
        ($old$IF k IN(3,4) AND gold+total>9000000000000000 THEN held:=total; END IF;$old$,
         $new$IF k IN(3,4,7) AND gold+total>9000000000000000 THEN held:=total; END IF;
  IF k=7 THEN
   now_us:=floor(extract(epoch FROM clock_timestamp())*1000000)::bigint;
   IF clock_timestamp()>=staff_deadline THEN
    RAISE EXCEPTION 'staff Market window ended' USING ERRCODE='OM902'; END IF;
   IF maker.expires_at_us<=now_us THEN RAISE EXCEPTION USING ERRCODE='OM006'; END IF;
   staff_plan:=jsonb_build_object(
    'world_id',w,'offer_id',o,'side',maker.side,'remaining',maker.remaining,
    'expires_at_us',maker.expires_at_us,'gold_returned',total-held,'gold_held',held,
    'items',COALESCE((SELECT jsonb_agg(jsonb_build_object(
        'item_id',value->'item'->'item_instance_id','units',value->'moved')
        ORDER BY moves.ordinal)
      FROM jsonb_array_elements(selected) WITH ORDINALITY AS moves(value,ordinal)), '[]'::jsonb));
   IF staff_dry_run THEN
    -- Roll back any lazily created balance or Inbox counter from planning.
    RAISE EXCEPTION USING ERRCODE='OM900';
   END IF;
   IF staff_expected IS NOT NULL AND staff_expected<>staff_plan THEN
    RAISE EXCEPTION 'staff Market preview changed' USING ERRCODE='OM905'; END IF;
  END IF;$new$),
        ($old$game_market_write.side$old$, $new$game_market_write_staff.side$new$),
        ($old$INSERT INTO game_market_settlements VALUES(t,o,w,c,a,k,fee,fee_cause,escrow_change,held,$old$,
         $new$INSERT INTO game_market_settlements VALUES(t,o,w,c,a,CASE WHEN k=7 THEN 3 ELSE k END,fee,fee_cause,escrow_change,held,$new$),
        ($old$WHEN k=3 THEN 3 ELSE 4 END;$old$, $new$WHEN k IN(3,7) THEN 3 ELSE 4 END;$new$),
        ($old$INSERT INTO game_market_event_outbox SELECT t,to_jsonb(r)-'created_xact_id',sha256(convert_to((to_jsonb(r)-'created_xact_id')::text,'UTF8')),now_us,now_us+2592000000000 FROM game_market_settlements r WHERE transaction_id=t;$old$,
         $new$INSERT INTO game_market_event_outbox
  SELECT t,event.payload,sha256(convert_to(event.payload::text,'UTF8')),now_us,now_us+2592000000000
  FROM game_market_settlements r
  CROSS JOIN LATERAL (SELECT game_market_settlement_payload(r) AS payload) event
  WHERE transaction_id=t;
  IF k=7 AND clock_timestamp()>=staff_deadline THEN
   RAISE EXCEPTION 'staff Market window ended' USING ERRCODE='OM902'; END IF;$new$),
        ($old$EXCEPTION WHEN SQLSTATE 'OM002' THEN$old$,
         $new$EXCEPTION WHEN SQLSTATE 'OM900' THEN RETURN convert_to(staff_plan::text,'UTF8');
 WHEN SQLSTATE 'OM002' THEN$new$)
    ) AS replacements(original, revised) LOOP
        IF strpos(writer, patch.original) = 0 THEN
            RAISE EXCEPTION 'Market writer shape changed at %', patch.original;
        END IF;
        writer := replace(writer, patch.original, patch.revised);
    END LOOP;

    SELECT pg_get_functiondef('game_market_complete(uuid)'::regprocedure) INTO STRICT proof;
    IF strpos(proof, 'payload=to_jsonb(r)-''created_xact_id''') = 0
        OR strpos(proof, 'OR NOT EXISTS(SELECT 1 FROM game_market_event_outbox WHERE transaction_id=t') = 0
    THEN
        RAISE EXCEPTION 'Market conservation outbox proof shape changed';
    END IF;
    proof := replace(proof, 'payload=to_jsonb(r)-''created_xact_id''',
                     'payload=game_market_settlement_payload(r)');
    EXECUTE replace(proof,
        'OR NOT EXISTS(SELECT 1 FROM game_market_event_outbox WHERE transaction_id=t',
        $check$OR (r.kind=3 AND r.actor IS NULL AND NOT EXISTS(
      SELECT 1 FROM game_market_operations
       WHERE transaction_id=t AND world_id=r.world_id AND kind=7
         AND occurrence=decode('0103','hex')||uuid_send(t)||int8send(1)
         AND outcome=decode('01','hex')||uuid_send(r.offer_id)))
  OR NOT EXISTS(SELECT 1 FROM game_market_event_outbox WHERE transaction_id=t$check$);

    EXECUTE format($definition$
        CREATE FUNCTION game_market_write_staff(
            w uuid,c uuid,s uuid,g numeric,lease numeric,cmd numeric,t uuid,k smallint,o uuid,
            key text,rev text,side smallint,units integer,price bigint,anonymous boolean,town integer,
            binding bytea,fee_cause bytea,staff_deadline timestamptz,staff_dry_run boolean,staff_expected jsonb
        ) RETURNS bytea LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS %L
    $definition$, writer);
END
$migration$;

REVOKE ALL ON FUNCTION game_market_write_staff(
    uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,
    bytea,bytea,timestamptz,boolean,jsonb
) FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;

-- Preview and settlement use the same locks and return paths. The transaction
-- owner must supply the expected plan authenticated by the ADM preview when
-- execution binds to one. The Market occurrence stores the immutable binding
-- and the settlement stores the amounts for exact recovery.
CREATE FUNCTION game_market_staff_cancel(
    w uuid,o uuid,t uuid,binding bytea,deadline timestamptz,dry_run boolean,expected jsonb
) RETURNS jsonb
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    outcome bytea;
    settlement game_market_settlements%ROWTYPE;
BEGIN
    IF w IS NULL OR NOT game_character_is_uuid_v7(w)
        OR o IS NULL OR NOT game_character_is_uuid_v7(o)
        OR t IS NULL OR NOT game_character_is_uuid_v7(t)
        OR octet_length(binding) IS DISTINCT FROM 32
        OR deadline IS NULL OR NOT isfinite(deadline) OR dry_run IS NULL
        OR (expected IS NOT NULL AND (dry_run OR jsonb_typeof(expected)<>'object'))
    THEN
        RAISE EXCEPTION 'invalid staff Market request' USING ERRCODE='22023';
    END IF;

    outcome := game_market_write_staff(w,NULL,NULL,NULL,NULL,NULL,t,7::smallint,o,
                                       NULL,NULL,NULL,NULL,NULL,NULL,NULL,binding,NULL,
                                       deadline,dry_run,expected);
    IF get_byte(outcome,0) <> 1 THEN
        IF dry_run AND get_byte(outcome,0) = ascii('{') THEN
            RETURN convert_from(outcome,'UTF8')::jsonb;
        END IF;
        RAISE EXCEPTION 'Market cancellation precondition failed' USING ERRCODE='OM904';
    END IF;

    SELECT * INTO STRICT settlement FROM game_market_settlements
    WHERE transaction_id=t AND world_id=w AND offer_id=o AND kind=3 AND actor IS NULL;
    IF settlement.moved_units>0 THEN
        RETURN jsonb_build_object('outcome','items_returned','settlement_id',t,
                                  'item_units',settlement.moved_units);
    ELSIF settlement.held_delta>0 THEN
        RETURN jsonb_build_object('outcome','gold_held','settlement_id',t,'gold',settlement.held_delta);
    END IF;
    RETURN jsonb_build_object('outcome','gold_returned','settlement_id',t,'gold',-settlement.escrow_delta);
END
$$;
REVOKE ALL ON FUNCTION game_market_staff_cancel(uuid,uuid,uuid,bytea,timestamptz,boolean,jsonb)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;

-- Guild staff receipts do not borrow a member's GameSessionId. They use the
-- same Guild name registry, aggregate revision and immutable event outbox.
CREATE TABLE game_guild_staff_renames (
    operation_id uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(operation_id)),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    guild_id uuid NOT NULL REFERENCES game_guilds,
    request_binding bytea NOT NULL CHECK (octet_length(request_binding) = 32),
    previous_name text NOT NULL CHECK (game_character_is_name(previous_name)),
    name text NOT NULL CHECK (game_character_is_name(name) AND name <> previous_name),
    previous_revision numeric(20,0) NOT NULL CHECK (previous_revision BETWEEN 1 AND 18446744073709551614),
    revision numeric(20,0) NOT NULL CHECK (revision = previous_revision + 1),
    occurred_at bigint NOT NULL CHECK (occurred_at > 0),
    created_xact_id xid8 NOT NULL UNIQUE DEFAULT pg_current_xact_id()
);
CREATE INDEX game_guild_staff_rename_guild ON game_guild_staff_renames(guild_id);
REVOKE ALL ON game_guild_staff_renames FROM PUBLIC, oteryn_game_runtime, oteryn_game_control,
    oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT SELECT ON game_guild_staff_renames TO oteryn_game_runtime, oteryn_game_control;
CREATE TRIGGER game_guild_staff_rename_stamp BEFORE INSERT ON game_guild_staff_renames
    FOR EACH ROW EXECUTE FUNCTION game_item_stamp_created_xact_id();
CREATE TRIGGER game_guild_staff_rename_immutable BEFORE UPDATE OR DELETE OR TRUNCATE
    ON game_guild_staff_renames FOR EACH STATEMENT EXECUTE FUNCTION game_guild_rows_immutable();

ALTER TABLE game_guild_event_outbox
    ALTER COLUMN occurrence DROP NOT NULL,
    ADD COLUMN staff_rename_id uuid UNIQUE REFERENCES game_guild_staff_renames,
    ADD CONSTRAINT game_guild_event_one_origin CHECK (num_nonnulls(occurrence,staff_rename_id)=1);

CREATE FUNCTION game_guild_staff_rename_payload(receipt game_guild_staff_renames)
RETURNS bytea
LANGUAGE sql STABLE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT convert_to(jsonb_build_object(
        'version',1, 'source','ADMIN', 'action','rename',
        'admin_operation_id',(receipt).operation_id,
        'world_id',(receipt).world_id, 'guild_id',(receipt).guild_id,
        'previous_name',(receipt).previous_name, 'name',(receipt).name,
        'previous_revision',(receipt).previous_revision::text, 'revision',(receipt).revision::text,
        'occurred_at_unix_ms',(receipt).occurred_at
    )::text,'UTF8')
$$;
REVOKE ALL ON FUNCTION game_guild_staff_rename_payload(game_guild_staff_renames) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_guild_staff_rename_payload(game_guild_staff_renames) TO oteryn_game_runtime;

DO $migration$
DECLARE
    definition text;
    begin_anchor text := E'\nBEGIN\n';
    event_guard record;
BEGIN
    SELECT pg_get_functiondef('game_guild_command_mutation()'::regprocedure) INTO STRICT definition;
    IF strpos(definition, begin_anchor)=0 THEN
        RAISE EXCEPTION 'Guild mutation guard shape changed';
    END IF;
    EXECUTE replace(definition, begin_anchor, $guard$
 staff_rename game_guild_staff_renames%ROWTYPE;
BEGIN
 SELECT * INTO staff_rename FROM game_guild_staff_renames WHERE created_xact_id=pg_current_xact_id();
 IF FOUND THEN
  IF TG_TABLE_NAME<>'game_guilds' OR TG_OP<>'UPDATE' THEN
   RAISE EXCEPTION 'staff rename owns only its Guild row' USING ERRCODE='23514';
  END IF;
  IF (OLD.world_id,OLD.guild_id,OLD.name,OLD.revision)
          IS DISTINCT FROM (staff_rename.world_id,staff_rename.guild_id,staff_rename.previous_name,staff_rename.previous_revision)
      OR OLD.state NOT IN(1,2)
      OR (NEW.name,NEW.revision) IS DISTINCT FROM (staff_rename.name,staff_rename.revision)
      OR (to_jsonb(OLD)-ARRAY['name','name_key','revision'])
          IS DISTINCT FROM (to_jsonb(NEW)-ARRAY['name','name_key','revision']) THEN
   RAISE EXCEPTION 'staff rename requires its exact Guild and revision transition' USING ERRCODE='23514';
  END IF;
  RETURN NEW;
 END IF;
$guard$);

    FOR event_guard IN SELECT * FROM (VALUES
        ('game_guild_event_allowed()', 'RETURN NEW;'),
        ('game_guild_event_proven()', 'RETURN NULL;')
    ) AS guards(signature, accepted) LOOP
        SELECT pg_get_functiondef(event_guard.signature::regprocedure) INTO STRICT definition;
        IF strpos(definition, begin_anchor)=0 THEN
            RAISE EXCEPTION 'Guild event guard shape changed for %', event_guard.signature;
        END IF;
        EXECUTE replace(definition, begin_anchor, format($guard$
BEGIN
 IF NEW.staff_rename_id IS NOT NULL THEN
  IF NEW.created_xact_id<>pg_current_xact_id() OR NOT EXISTS (
    SELECT 1 FROM game_guild_staff_renames staff_rename
    WHERE staff_rename.operation_id=NEW.staff_rename_id AND staff_rename.guild_id=NEW.guild_id
      AND NEW.event_id=staff_rename.operation_id AND staff_rename.created_xact_id=pg_current_xact_id()
      AND NEW.occurred_at=staff_rename.occurred_at
      AND NEW.payload=game_guild_staff_rename_payload(staff_rename)) THEN
   RAISE EXCEPTION 'Guild staff event requires its exact same-transaction rename' USING ERRCODE='23514';
  END IF;
  %s
 END IF;
$guard$, event_guard.accepted));
    END LOOP;
END
$migration$;

CREATE FUNCTION game_guild_staff_rename_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_guilds g
        WHERE (g.world_id,g.guild_id,g.name,g.revision)=(NEW.world_id,NEW.guild_id,NEW.name,NEW.revision)
          AND g.state IN (1,2)
    ) OR NOT EXISTS (
        SELECT 1 FROM game_guild_event_outbox event
        WHERE event.staff_rename_id=NEW.operation_id AND event.created_xact_id=pg_current_xact_id()
    ) THEN
        RAISE EXCEPTION 'Guild staff rename requires its native effect and event' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION game_guild_staff_rename_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_guild_staff_rename_proven AFTER INSERT ON game_guild_staff_renames
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_guild_staff_rename_proven();

CREATE FUNCTION game_guild_staff_rename(
    w uuid,g uuid,t uuid,binding bytea,expected_revision numeric,new_name text,deadline timestamptz,dry_run boolean
) RETURNS jsonb
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    guild game_guilds%ROWTYPE;
    receipt game_guild_staff_renames%ROWTYPE;
    now_ms bigint;
    event_payload bytea;
    duplicate_constraint text;
BEGIN
    IF w IS NULL OR NOT game_character_is_uuid_v7(w)
        OR g IS NULL OR NOT game_character_is_uuid_v7(g)
        OR t IS NULL OR NOT game_character_is_uuid_v7(t)
        OR octet_length(binding) IS DISTINCT FROM 32
        OR expected_revision IS NULL OR expected_revision NOT BETWEEN 1 AND 18446744073709551614
        OR trunc(expected_revision)<>expected_revision
        OR NOT coalesce(game_character_is_name(new_name),false)
        OR deadline IS NULL OR NOT isfinite(deadline) OR dry_run IS NULL
    THEN
        RAISE EXCEPTION 'invalid staff Guild rename' USING ERRCODE='22023';
    END IF;

    PERFORM pg_advisory_xact_lock(hashtextextended('staff-guild-rename:'||t::text,0));
    SELECT * INTO receipt FROM game_guild_staff_renames WHERE operation_id=t;
    IF FOUND THEN
        IF dry_run OR (receipt.world_id,receipt.guild_id,receipt.request_binding,receipt.previous_revision,receipt.name)
                IS DISTINCT FROM (w,g,binding,expected_revision,new_name) THEN
            RAISE EXCEPTION 'conflicting staff Guild command' USING ERRCODE='OG903';
        END IF;
    ELSE
        IF clock_timestamp()>=deadline THEN
            RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902';
        END IF;
        SELECT * INTO guild FROM game_guilds WHERE world_id=w AND guild_id=g FOR UPDATE;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'Guild unavailable in World' USING ERRCODE='OG901';
        END IF;
        IF guild.revision<>expected_revision THEN
            RAISE EXCEPTION 'staff Guild revision changed' USING ERRCODE='OG905';
        END IF;
        IF guild.state NOT IN (1,2) OR guild.name=new_name OR EXISTS (
            SELECT 1 FROM game_guilds
            WHERE world_id=w AND name_key=game_character_name_key(new_name) AND state<>4 AND guild_id<>g
        ) THEN
            RAISE EXCEPTION 'Guild rename precondition failed' USING ERRCODE='OG904';
        END IF;
        IF clock_timestamp()>=deadline THEN
            RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902';
        END IF;
        now_ms := floor(extract(epoch FROM transaction_timestamp()) * 1000)::bigint;
        IF dry_run THEN
            RETURN jsonb_build_object('guild_id',g,'previous_name',guild.name,'name',new_name,
                                      'previous_revision',guild.revision::text,'revision',(guild.revision+1)::text);
        END IF;
        INSERT INTO game_guild_staff_renames(operation_id,world_id,guild_id,request_binding,
                previous_name,name,previous_revision,revision,occurred_at)
        VALUES(t,w,g,binding,guild.name,new_name,guild.revision,guild.revision+1,now_ms)
        RETURNING * INTO receipt;
        BEGIN
            UPDATE game_guilds SET name=new_name, revision=receipt.revision
            WHERE world_id=w AND guild_id=g;
        EXCEPTION WHEN unique_violation THEN
            GET STACKED DIAGNOSTICS duplicate_constraint = CONSTRAINT_NAME;
            IF duplicate_constraint='game_guild_live_name' THEN
                RAISE EXCEPTION 'Guild name is already in use' USING ERRCODE='OG904';
            END IF;
            RAISE;
        END;
        event_payload := game_guild_staff_rename_payload(receipt);
        INSERT INTO game_guild_event_outbox(event_id,guild_id,occurred_at,payload,payload_sha256,staff_rename_id)
        VALUES(t,g,now_ms,event_payload,sha256(event_payload),t);
        IF clock_timestamp()>=deadline THEN
            RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902';
        END IF;
    END IF;
    RETURN jsonb_build_object('guild_id',receipt.guild_id,'previous_name',receipt.previous_name,
        'name',receipt.name,'previous_revision',receipt.previous_revision::text,'revision',receipt.revision::text);
END
$$;
REVOKE ALL ON FUNCTION game_guild_staff_rename(uuid,uuid,uuid,bytea,numeric,text,timestamptz,boolean)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;

-- One compact House impact snapshot reuses the native disposition census and
-- bound-item recipient rules. The possession and content locks are the ones
-- required by disposition, so the consumer can re-read the same view before
-- admitting an effect. It does not start a disposition job.
CREATE FUNCTION game_house_staff_disposition_snapshot(w uuid,h text,expected_revision numeric)
RETURNS jsonb
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    anchor game_house_ownership%ROWTYPE;
    property game_house_properties%ROWTYPE;
    item_count bigint;
    expected_count bigint;
    bound_to_other bigint;
    contents_digest text;
BEGIN
    IF w IS NULL OR NOT game_character_is_uuid_v7(w) OR NOT game_house_scope_key_valid(h)
        OR expected_revision IS NULL OR expected_revision NOT BETWEEN 1 AND 18446744073709551615
        OR trunc(expected_revision)<>expected_revision THEN
        RAISE EXCEPTION 'invalid staff House selection' USING ERRCODE='22023';
    END IF;
    -- Native content writers pin the anchor FOR SHARE. Keep it pinned during
    -- census selection; do not wait behind a release that locked property first.
    SELECT * INTO anchor FROM game_house_ownership
    WHERE world_id=w AND house_key=h FOR NO KEY UPDATE;
    IF NOT FOUND THEN RAISE EXCEPTION 'House unavailable in World' USING ERRCODE='OH901'; END IF;
    SELECT * INTO property FROM game_house_properties
    WHERE world_id=w AND house_key=h FOR SHARE NOWAIT;
    IF NOT FOUND THEN RAISE EXCEPTION 'House unavailable in World' USING ERRCODE='OH901'; END IF;
    IF property.revision<>expected_revision THEN
        RAISE EXCEPTION 'staff House revision changed' USING ERRCODE='OH905';
    END IF;
    IF property.kind NOT IN ('private_house','shop') OR property.state<>3
        OR property.owner_character_id IS NULL OR anchor.owner_guild_id IS NOT NULL
        OR (anchor.owner_character_id,anchor.ownership_revision,anchor.acquisition_receipt_ref)
           IS DISTINCT FROM (property.owner_character_id,property.ownership_generation,property.acquisition_receipt_ref)
        OR EXISTS (SELECT 1 FROM game_house_sale_offers
                   WHERE world_id=w AND house_key=h AND state IN (1,2))
        OR EXISTS (SELECT 1 FROM game_house_dispositions
                   WHERE world_id=w AND house_key=h AND state IN (1,2,3) AND released_at IS NULL)
    THEN
        RAISE EXCEPTION 'staff House disposition precondition failed' USING ERRCODE='OH904';
    END IF;
    SELECT count(*) INTO expected_count FROM (
        SELECT item_instance_id FROM game_item_house_interior_locations WHERE world_id=w AND house_key=h
        UNION ALL
        SELECT item_instance_id FROM game_house_nested_reclaim_provenance WHERE world_id=w AND house_key=h
        LIMIT 2001
    ) locations;
    SELECT count(*),count(*) FILTER(WHERE s.reclaim_subject_character_id<>property.owner_character_id),
           encode(sha256(convert_to(coalesce(string_agg(
               jsonb_build_array(s.item_instance_id,s.reclaim_subject_character_id,
                                 s.source_location,s.source_provenance,s.source_item)::text,
               ',' ORDER BY s.item_instance_id),''),'UTF8')),'hex')
      INTO item_count,bound_to_other,contents_digest
      FROM (SELECT * FROM game_house_disposition_container_sources(w,h)
            ORDER BY item_instance_id LIMIT 2001) s;
    IF expected_count>2000 OR item_count>2000 THEN
        RAISE EXCEPTION 'staff House census exceeds native limit' USING ERRCODE='54000';
    END IF;
    IF item_count<>expected_count THEN
        RAISE EXCEPTION 'staff House census has incomplete custody' USING ERRCODE='OH904';
    END IF;
    RETURN jsonb_build_object(
        'world_id',w,'house_key',h,'owner_character_id',property.owner_character_id,
        'revision',property.revision::text,'ownership_generation',property.ownership_generation::text,
        'acl_revision',property.acl_revision::text,'item_count',item_count,
        'bound_to_other',bound_to_other,'contents_digest',contents_digest);
END
$$;
REVOKE ALL ON FUNCTION game_house_staff_disposition_snapshot(uuid,text,numeric)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;

-- Resolve a stored preview from the original committed planning attempt.
-- Match the exact signed scope, actor, and intent apart from delivery metadata.
CREATE FUNCTION game_adm_g12_preview_impact(r jsonb)
RETURNS jsonb LANGUAGE sql SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT p.preview->'impact'
    FROM admin_effect_previews p JOIN admin_effect_attempts original USING(request_id)
    WHERE p.preview_digest=r #>> '{params,preview_digest}' AND p.valid_until>clock_timestamp()
      AND original.state='committed'
      AND original.envelope->>'operation'=r->>'operation'
      AND original.envelope->'operation_version'=r->'operation_version'
      AND original.envelope->'target'=r->'target'
      AND original.envelope #>> '{actor,admin_id}'=r #>> '{actor,admin_id}'
      AND original.envelope #>> '{actor,permission}'=r #>> '{actor,permission}'
      AND original.envelope->'reason'=r->'reason'
      AND original.envelope->'risk_class'=r->'risk_class'
      AND (original.envelope->'params')-'preview_digest'=(r->'params')-'preview_digest'
    FOR SHARE OF p, original
$$;
REVOKE ALL ON FUNCTION game_adm_g12_preview_impact(jsonb) FROM PUBLIC;

-- Runtime entry for an authenticated, journaled Guild rename. The existing
-- GPO-0 fence keeps the grants and delivery owner current until commit.
CREATE FUNCTION game_guild_admin_rename(r jsonb, agent text, plan_only boolean)
RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    disposition text;
    approved_impact jsonb;
    observed_impact jsonb;
    w uuid := (r #>> '{target,world_id}')::uuid;
    g uuid := (r #>> '{params,guild_id}')::uuid;
BEGIN
    IF r->>'operation' IS DISTINCT FROM 'guild.rename' OR r->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR (r #>> '{actor,permission}') IS DISTINCT FROM 'game.player.manage'
        OR r->>'risk_class' IS NULL OR r->>'risk_class' NOT IN ('R3','R4')
        OR jsonb_typeof(r->'dry_run') IS DISTINCT FROM 'boolean'
        OR plan_only IS NULL OR (r->>'dry_run'='true' AND NOT plan_only)
        OR jsonb_strip_nulls(r->'target') IS DISTINCT FROM jsonb_build_object('world_id',w)
        OR w IS NULL OR g IS NULL THEN
        RAISE EXCEPTION 'invalid staff Guild command' USING ERRCODE='22023';
    END IF;
    disposition := game_admin_lock_effect_attempt(r,agent);
    IF disposition='conflict' THEN RAISE EXCEPTION 'conflicting Guild delivery' USING ERRCODE='OG903'; END IF;
    IF disposition='superseded' THEN RAISE EXCEPTION 'Guild delivery owner changed' USING ERRCODE='OG906'; END IF;
    IF disposition<>'registered' THEN RAISE EXCEPTION 'Guild delivery is not executable' USING ERRCODE='OG907'; END IF;
    disposition := game_admin_authorize_effect(r,jsonb_build_array(jsonb_build_object('world_id',w,'guild_id',g)),true);
    IF disposition='expired' THEN RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902'; END IF;
    IF disposition<>'authorized' THEN RAISE EXCEPTION 'staff Guild authority missing' USING ERRCODE='OG907'; END IF;
    IF NOT plan_only AND (r #>> '{params,preview_digest}' IS NOT NULL OR r->>'risk_class'='R4') THEN
        approved_impact := game_adm_g12_preview_impact(r);
        IF approved_impact->>'kind' IS DISTINCT FROM 'guild_rename' THEN
            RAISE EXCEPTION 'Guild preview unavailable' USING ERRCODE='OG905';
        END IF;
        observed_impact := game_guild_staff_rename(
            w,g,(r->>'admin_operation_id')::uuid,sha256(convert_to(r::text,'UTF8')),
            (r #>> '{params,expected_revision}')::numeric,r #>> '{params,name}',
            (r->>'expires_at')::timestamptz,true);
        IF observed_impact IS DISTINCT FROM approved_impact-'kind' THEN
            RAISE EXCEPTION 'Guild preview changed' USING ERRCODE='OG905';
        END IF;
    END IF;
    RETURN game_guild_staff_rename(
        w,g,(r->>'admin_operation_id')::uuid,sha256(convert_to(r::text,'UTF8')),
        (r #>> '{params,expected_revision}')::numeric,r #>> '{params,name}',
        (r->>'expires_at')::timestamptz,plan_only);
END
$$;
REVOKE ALL ON FUNCTION game_guild_admin_rename(jsonb,text,boolean)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_guild_admin_rename(jsonb,text,boolean) TO oteryn_game_runtime;

-- Market execution accepts the authenticated intent, never a caller-supplied
-- World, offer owner or preview plan. The durable Game preview is compared to
-- the actual settlement facts again under the Market locks.
CREATE FUNCTION game_market_admin_cancel(r jsonb, agent text, plan_only boolean)
RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    decision text;
    w uuid := (r #>> '{target,world_id}')::uuid;
    o uuid := (r #>> '{params,offer_id}')::uuid;
    selected_preview text := r #>> '{params,preview_digest}';
    expected jsonb;
BEGIN
    IF r->>'operation' IS DISTINCT FROM 'market.offer.cancel' OR r->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR (r #>> '{actor,permission}') IS DISTINCT FROM 'game.economy.moderate'
        OR r->>'risk_class' IS NULL OR r->>'risk_class' NOT IN ('R2','R3','R4')
        OR jsonb_typeof(r->'dry_run') IS DISTINCT FROM 'boolean'
        OR plan_only IS NULL OR (r->>'dry_run'='true' AND NOT plan_only)
        OR jsonb_strip_nulls(r->'target') IS DISTINCT FROM jsonb_build_object('world_id',w)
        OR w IS NULL OR o IS NULL THEN
        RAISE EXCEPTION 'invalid staff Market command' USING ERRCODE='22023';
    END IF;
    decision := game_admin_lock_effect_attempt(r,agent);
    IF decision='conflict' THEN RAISE EXCEPTION 'conflicting Market delivery' USING ERRCODE='OM903'; END IF;
    IF decision='superseded' THEN RAISE EXCEPTION 'Market delivery owner changed' USING ERRCODE='OM906'; END IF;
    IF decision<>'registered' THEN RAISE EXCEPTION 'Market delivery is not executable' USING ERRCODE='OM907'; END IF;
    decision := game_admin_authorize_effect(r,jsonb_build_array(jsonb_build_object('world_id',w,'offer_id',o)),true);
    IF decision='expired' THEN RAISE EXCEPTION 'staff Market window ended' USING ERRCODE='OM902'; END IF;
    IF decision<>'authorized' THEN RAISE EXCEPTION 'staff Market authority missing' USING ERRCODE='OM907'; END IF;
    IF NOT plan_only AND (selected_preview IS NOT NULL OR r->>'risk_class'='R4') THEN
        expected := game_adm_g12_preview_impact(r)->'plan';
        IF jsonb_typeof(expected) IS DISTINCT FROM 'object' THEN
            RAISE EXCEPTION 'Market preview unavailable' USING ERRCODE='OM905';
        END IF;
    END IF;
    RETURN game_market_staff_cancel(w,o,(r->>'admin_operation_id')::uuid,
        sha256(convert_to(r::text,'UTF8')),(r->>'expires_at')::timestamptz,plan_only,expected);
END
$$;
REVOKE ALL ON FUNCTION game_market_admin_cancel(jsonb,text,boolean)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_market_admin_cancel(jsonb,text,boolean) TO oteryn_game_runtime;
