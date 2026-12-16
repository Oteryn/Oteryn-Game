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

    SELECT pg_get_functiondef('game_market_complete(uuid,uuid)'::regprocedure) INTO STRICT proof;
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

CREATE TABLE game_guild_staff_member_removals (
    operation_id uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(operation_id)),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    guild_id uuid NOT NULL REFERENCES game_guilds,
    character_id uuid NOT NULL REFERENCES game_character_roots,
    account_id uuid NOT NULL,
    request_binding bytea NOT NULL CHECK (octet_length(request_binding)=32),
    rank smallint NOT NULL CHECK (rank BETWEEN 2 AND 20),
    previous_revision numeric(20,0) NOT NULL CHECK (previous_revision BETWEEN 1 AND 18446744073709551614),
    revision numeric(20,0) NOT NULL CHECK (revision=previous_revision+1),
    vice_deficit_since bigint,
    occurred_at bigint NOT NULL CHECK (occurred_at>0),
    created_xact_id xid8 NOT NULL UNIQUE DEFAULT pg_current_xact_id()
);
REVOKE ALL ON game_guild_staff_member_removals FROM PUBLIC, oteryn_game_runtime, oteryn_game_control,
    oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT SELECT ON game_guild_staff_member_removals TO oteryn_game_runtime, oteryn_game_control;
CREATE TRIGGER game_guild_staff_member_removal_stamp BEFORE INSERT ON game_guild_staff_member_removals
    FOR EACH ROW EXECUTE FUNCTION game_item_stamp_created_xact_id();
CREATE TRIGGER game_guild_staff_member_removal_immutable BEFORE UPDATE OR DELETE OR TRUNCATE
    ON game_guild_staff_member_removals FOR EACH STATEMENT EXECUTE FUNCTION game_guild_rows_immutable();

CREATE FUNCTION game_guild_staff_member_removal_result(receipt game_guild_staff_member_removals)
RETURNS jsonb LANGUAGE sql STABLE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT jsonb_build_object('guild_id',(receipt).guild_id,'character_id',(receipt).character_id,
        'removed_rank',(receipt).rank,'previous_revision',(receipt).previous_revision::text,
        'revision',(receipt).revision::text)
$$;
CREATE FUNCTION game_guild_staff_member_removal_payload(receipt game_guild_staff_member_removals)
RETURNS bytea LANGUAGE sql STABLE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT convert_to((game_guild_staff_member_removal_result(receipt) || jsonb_build_object(
        'version',1,'source','ADMIN','action','remove_member','admin_operation_id',(receipt).operation_id,
        'world_id',(receipt).world_id,'occurred_at_unix_ms',(receipt).occurred_at))::text,'UTF8')
$$;
REVOKE ALL ON FUNCTION game_guild_staff_member_removal_result(game_guild_staff_member_removals),
    game_guild_staff_member_removal_payload(game_guild_staff_member_removals) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_guild_staff_member_removal_result(game_guild_staff_member_removals),
    game_guild_staff_member_removal_payload(game_guild_staff_member_removals) TO oteryn_game_runtime;

ALTER TABLE game_guild_event_outbox
    ALTER COLUMN occurrence DROP NOT NULL,
    ADD COLUMN staff_rename_id uuid UNIQUE REFERENCES game_guild_staff_renames,
    ADD COLUMN staff_member_removal_id uuid UNIQUE REFERENCES game_guild_staff_member_removals,
    ADD CONSTRAINT game_guild_event_one_origin CHECK (num_nonnulls(occurrence,staff_rename_id,staff_member_removal_id)=1);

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
 staff_removal game_guild_staff_member_removals%ROWTYPE;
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
 SELECT * INTO staff_removal FROM game_guild_staff_member_removals WHERE created_xact_id=pg_current_xact_id();
 IF FOUND THEN
  IF TG_TABLE_NAME='game_guild_members' AND TG_OP='DELETE' THEN
   IF (OLD.guild_id,OLD.character_id,OLD.rank_level)=(staff_removal.guild_id,staff_removal.character_id,staff_removal.rank) THEN
    RETURN OLD;
   END IF;
  ELSIF TG_TABLE_NAME='game_account_guild_leadership' AND TG_OP='DELETE' THEN
   IF staff_removal.rank=2 AND (OLD.guild_id,OLD.character_id,OLD.account_id)
       =(staff_removal.guild_id,staff_removal.character_id,staff_removal.account_id) THEN
    RETURN OLD;
   END IF;
  ELSIF TG_TABLE_NAME='game_guilds' AND TG_OP='UPDATE' THEN
   IF (OLD.world_id,OLD.guild_id,OLD.revision)=(staff_removal.world_id,staff_removal.guild_id,staff_removal.previous_revision)
       AND OLD.state IN (1,2) AND NEW.revision=staff_removal.revision
       AND NEW.vice_deficit_since IS NOT DISTINCT FROM staff_removal.vice_deficit_since
       AND (to_jsonb(OLD)-ARRAY['name_key','revision','vice_deficit_since'])
           =(to_jsonb(NEW)-ARRAY['name_key','revision','vice_deficit_since']) THEN
    RETURN NEW;
   END IF;
  END IF;
  RAISE EXCEPTION 'staff Guild removal requires its exact member and Guild transition' USING ERRCODE='23514';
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
  %1$s
 END IF;
 IF NEW.staff_member_removal_id IS NOT NULL THEN
  IF NEW.created_xact_id<>pg_current_xact_id() OR NOT EXISTS (
    SELECT 1 FROM game_guild_staff_member_removals removal
    WHERE removal.operation_id=NEW.staff_member_removal_id AND removal.guild_id=NEW.guild_id
      AND NEW.event_id=removal.operation_id AND removal.created_xact_id=pg_current_xact_id()
      AND NEW.occurred_at=removal.occurred_at
      AND NEW.payload=game_guild_staff_member_removal_payload(removal)) THEN
   RAISE EXCEPTION 'Guild staff event requires its exact same-transaction member removal' USING ERRCODE='23514';
  END IF;
  %1$s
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

CREATE FUNCTION game_guild_staff_member_removal_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_guilds g
        WHERE (g.world_id,g.guild_id,g.revision)=(NEW.world_id,NEW.guild_id,NEW.revision)
          AND g.state IN (1,2) AND g.vice_deficit_since IS NOT DISTINCT FROM NEW.vice_deficit_since
    ) OR EXISTS (
        SELECT 1 FROM game_guild_members m WHERE (m.guild_id,m.character_id)=(NEW.guild_id,NEW.character_id)
    ) OR EXISTS (
        SELECT 1 FROM game_account_guild_leadership l
        WHERE (l.guild_id,l.character_id)=(NEW.guild_id,NEW.character_id)
    ) OR NOT EXISTS (
        SELECT 1 FROM game_guild_event_outbox event
        WHERE event.staff_member_removal_id=NEW.operation_id AND event.created_xact_id=pg_current_xact_id()
    ) THEN
        RAISE EXCEPTION 'staff Guild removal requires its native effect and event' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION game_guild_staff_member_removal_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_guild_staff_member_removal_proven AFTER INSERT ON game_guild_staff_member_removals
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_guild_staff_member_removal_proven();

CREATE FUNCTION game_guild_staff_remove_member(
    w uuid,g uuid,c uuid,t uuid,binding bytea,expected_revision numeric,deadline timestamptz,dry_run boolean
) RETURNS jsonb
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    guild game_guilds%ROWTYPE;
    receipt game_guild_staff_member_removals%ROWTYPE;
    event_payload bytea;
    vice_count bigint;
BEGIN
    IF w IS NULL OR NOT game_character_is_uuid_v7(w) OR g IS NULL OR NOT game_character_is_uuid_v7(g)
        OR c IS NULL OR NOT game_character_is_uuid_v7(c) OR t IS NULL OR NOT game_character_is_uuid_v7(t)
        OR octet_length(binding) IS DISTINCT FROM 32
        OR expected_revision IS NULL OR expected_revision NOT BETWEEN 1 AND 18446744073709551614
        OR trunc(expected_revision)<>expected_revision
        OR deadline IS NULL OR NOT isfinite(deadline) OR dry_run IS NULL
    THEN
        RAISE EXCEPTION 'invalid staff Guild member removal' USING ERRCODE='22023';
    END IF;

    PERFORM pg_advisory_xact_lock(hashtextextended('staff-guild-remove-member:'||t::text,0));
    SELECT * INTO receipt FROM game_guild_staff_member_removals WHERE operation_id=t;
    IF FOUND THEN
        IF dry_run OR (receipt.world_id,receipt.guild_id,receipt.character_id,receipt.request_binding,receipt.previous_revision)
            IS DISTINCT FROM (w,g,c,binding,expected_revision) THEN
            RAISE EXCEPTION 'conflicting staff Guild command' USING ERRCODE='OG903';
        END IF;
        RETURN game_guild_staff_member_removal_result(receipt);
    END IF;
    IF clock_timestamp()>=deadline THEN
        RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902';
    END IF;
    SELECT account_id INTO receipt.account_id FROM game_character_roots
    WHERE world_id=w AND character_id=c AND lifecycle=1 FOR UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Character unavailable in World' USING ERRCODE='OG901';
    END IF;
    SELECT * INTO guild FROM game_guilds WHERE world_id=w AND guild_id=g FOR UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Guild unavailable in World' USING ERRCODE='OG901';
    END IF;
    IF guild.revision<>expected_revision THEN
        RAISE EXCEPTION 'staff Guild revision changed' USING ERRCODE='OG905';
    END IF;
    SELECT rank_level INTO receipt.rank FROM game_guild_members WHERE guild_id=g AND character_id=c FOR UPDATE;
    IF NOT FOUND OR receipt.rank=1 OR guild.state NOT IN (1,2) THEN
        RAISE EXCEPTION 'Guild removal requires a current non-leader member' USING ERRCODE='OG904';
    END IF;
    IF receipt.rank=2 THEN
        PERFORM 1 FROM game_account_guild_leadership l
        WHERE l.account_id=receipt.account_id AND l.guild_id=g AND l.character_id=c FOR UPDATE;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'vice leadership binding is missing' USING ERRCODE='23514';
        END IF;
    END IF;
    receipt.operation_id := t;
    receipt.world_id := w;
    receipt.guild_id := g;
    receipt.character_id := c;
    receipt.request_binding := binding;
    receipt.previous_revision := guild.revision;
    receipt.revision := guild.revision+1;
    receipt.occurred_at := floor(extract(epoch FROM transaction_timestamp())*1000)::bigint;
    receipt.vice_deficit_since := guild.vice_deficit_since;
    SELECT count(*) INTO vice_count FROM game_guild_members WHERE guild_id=g AND rank_level=2 AND character_id<>c;
    IF guild.state=2 AND vice_count<4 THEN
        receipt.vice_deficit_since := coalesce(guild.vice_deficit_since,receipt.occurred_at);
    END IF;
    IF clock_timestamp()>=deadline THEN
        RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902';
    END IF;
    IF dry_run THEN
        RETURN game_guild_staff_member_removal_result(receipt);
    END IF;

    receipt.created_xact_id := pg_current_xact_id();
    INSERT INTO game_guild_staff_member_removals SELECT (receipt).*;
    DELETE FROM game_guild_members WHERE guild_id=g AND character_id=c;
    IF receipt.rank=2 THEN
        DELETE FROM game_account_guild_leadership l WHERE l.account_id=receipt.account_id AND l.guild_id=g AND l.character_id=c;
    END IF;
    UPDATE game_guilds SET revision=receipt.revision,vice_deficit_since=receipt.vice_deficit_since WHERE guild_id=g;
    event_payload := game_guild_staff_member_removal_payload(receipt);
    INSERT INTO game_guild_event_outbox(event_id,guild_id,occurred_at,payload,payload_sha256,staff_member_removal_id)
    VALUES(t,g,receipt.occurred_at,event_payload,sha256(event_payload),t);
    RETURN game_guild_staff_member_removal_result(receipt);
END
$$;
REVOKE ALL ON FUNCTION game_guild_staff_remove_member(uuid,uuid,uuid,uuid,bytea,numeric,timestamptz,boolean)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;

-- Match the native tree census and ordered batch packing. A tree is grouped
-- only across the same reclaim subject, and a batch cannot split a tree.
CREATE FUNCTION game_house_admin_batch_count(w uuid,h text) RETURNS integer
LANGUAGE sql STABLE SET search_path=pg_catalog,public,pg_temp AS $$
    WITH RECURSIVE source AS MATERIALIZED (
        SELECT s.item_instance_id AS item,s.reclaim_subject_character_id AS subject,
            (s.source_location->>'parent_item_instance_id')::uuid AS parent,
            (SELECT depth FROM game_house_container_root(s.item_instance_id)) AS original_depth
        FROM game_house_disposition_container_sources(w,h) s
    ), walk(item,node,parent,subject,hops) AS (
        SELECT item,item,parent,subject,0 FROM source
        UNION ALL
        SELECT walk.item,s.item,s.parent,walk.subject,walk.hops+1
        FROM walk JOIN source s ON s.item=walk.parent AND s.subject=walk.subject WHERE walk.hops<8
    ), roots AS (
        SELECT DISTINCT ON (item) item,node FROM walk ORDER BY item,hops DESC
    ), trees AS (
        SELECT r.node,count(*)::integer AS size FROM roots r GROUP BY r.node
    ), ordered AS (
        SELECT row_number() OVER (ORDER BY s.original_depth DESC,t.node) AS row_index,t.size
        FROM trees t JOIN source s ON s.item=t.node
    ), packs(row_index,batch,root_count,member_count) AS (
        SELECT 0::bigint,1,0,0
        UNION ALL
        SELECT o.row_index,p.batch+out_of_room.value::integer,
            CASE WHEN out_of_room.value THEN 1 ELSE p.root_count+1 END,
            CASE WHEN out_of_room.value THEN o.size ELSE p.member_count+o.size END
        FROM packs p JOIN ordered o ON o.row_index=p.row_index+1
        CROSS JOIN LATERAL (SELECT p.root_count=100 OR p.member_count+o.size>500 AS value) out_of_room
    ) SELECT max(batch) FROM packs
$$;
REVOKE ALL ON FUNCTION game_house_admin_batch_count(uuid,text) FROM PUBLIC,oteryn_game_runtime,
    oteryn_game_control,oteryn_game_admin_agent,oteryn_game_admin_read;

-- One compact House impact snapshot reuses the native disposition census and
-- bound-item recipient rules. The possession and content locks are the ones
-- required by disposition, so the consumer can re-read the same view before
-- admitting an effect. It does not start a disposition job.
CREATE FUNCTION game_house_staff_disposition_snapshot(w uuid,h text,expected_revision numeric, accepted_sale uuid DEFAULT NULL, lock_rows boolean DEFAULT true)
RETURNS jsonb
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    anchor game_house_ownership%ROWTYPE;
    property game_house_properties%ROWTYPE;
    transfer game_house_sale_offers%ROWTYPE;
    item_count bigint;
    expected_count bigint;
    bound_to_other bigint;
    contents_digest text;
BEGIN
    IF w IS NULL OR NOT game_character_is_uuid_v7(w) OR NOT game_house_scope_key_valid(h)
        OR lock_rows IS NULL OR (lock_rows AND (expected_revision IS NULL
            OR expected_revision NOT BETWEEN 1 AND 18446744073709551615
            OR trunc(expected_revision)<>expected_revision)) THEN
        RAISE EXCEPTION 'invalid staff House selection' USING ERRCODE='22023';
    END IF;
    -- Native content writers pin the anchor FOR SHARE. Keep it pinned during
    -- census selection; do not wait behind a release that locked property first.
    IF lock_rows THEN
        SELECT * INTO anchor FROM game_house_ownership WHERE world_id=w AND house_key=h FOR NO KEY UPDATE;
        SELECT * INTO property FROM game_house_properties WHERE world_id=w AND house_key=h FOR SHARE NOWAIT;
    ELSE
        SELECT * INTO anchor FROM game_house_ownership WHERE world_id=w AND house_key=h;
        SELECT * INTO property FROM game_house_properties WHERE world_id=w AND house_key=h;
    END IF;
    IF anchor.world_id IS NULL OR property.world_id IS NULL THEN
        RAISE EXCEPTION 'House unavailable in World' USING ERRCODE='OH901';
    END IF;
    IF lock_rows AND property.revision IS DISTINCT FROM expected_revision THEN
        RAISE EXCEPTION 'staff House revision changed' USING ERRCODE='OH905';
    END IF;
    IF property.kind NOT IN ('private_house','shop') OR property.state<>3
        OR property.owner_character_id IS NULL OR anchor.owner_guild_id IS NOT NULL
        OR (anchor.owner_character_id,anchor.ownership_revision,anchor.acquisition_receipt_ref)
           IS DISTINCT FROM (property.owner_character_id,property.ownership_generation,property.acquisition_receipt_ref)
        OR EXISTS (SELECT 1 FROM game_house_sale_offers
                   WHERE world_id=w AND house_key=h AND state IN (1,2) AND offer_id IS DISTINCT FROM accepted_sale)
    THEN
        RAISE EXCEPTION 'staff House disposition precondition failed' USING ERRCODE='OH904';
    END IF;
    IF accepted_sale IS NOT NULL THEN
        IF lock_rows THEN
            PERFORM 1 FROM game_house_sale_offers WHERE offer_id=accepted_sale FOR SHARE NOWAIT;
        END IF;
        SELECT * INTO transfer FROM game_house_sale_offers
            WHERE offer_id=accepted_sale AND world_id=w AND house_key=h AND state=2
              AND seller=property.owner_character_id AND ownership_revision=property.ownership_generation
              AND due_at<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
        IF NOT FOUND OR NOT EXISTS (SELECT 1 FROM game_house_sale_holds hold WHERE hold.offer_id=accepted_sale
            AND hold.refund=transfer.price+transfer.rent AND hold.incoming=transfer.price)
            OR NOT EXISTS (SELECT 1 FROM game_house_dispositions d WHERE d.operation_id=transfer.disposition
                           AND d.state=1 AND d.released_at IS NULL) THEN
            RAISE EXCEPTION 'House transfer requires its accepted, due native sale' USING ERRCODE='OH904';
        END IF;
    END IF;
    IF EXISTS (SELECT 1 FROM game_house_dispositions d WHERE d.world_id=w AND d.house_key=h
        AND d.state IN (1,2,3) AND d.released_at IS NULL AND d.operation_id IS DISTINCT FROM transfer.disposition) THEN
        RAISE EXCEPTION 'House already has a current disposition' USING ERRCODE='OH904';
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
        'bound_to_other',bound_to_other,'contents_digest',contents_digest,
        'drain_batches',game_house_admin_batch_count(w,h),
        'sale',CASE WHEN accepted_sale IS NOT NULL THEN jsonb_build_object('offer_id',accepted_sale,
            'recipient',transfer.recipient,'price',transfer.price,'rent',transfer.rent,'due_at_unix_ms',transfer.due_at) END);
END
$$;
REVOKE ALL ON FUNCTION game_house_staff_disposition_snapshot(uuid,text,numeric,uuid,boolean)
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

-- Runtime entry for an authenticated, journaled Guild member removal. The existing
-- GPO-0 fence keeps the grants and delivery owner current until commit.
CREATE FUNCTION game_guild_admin_remove_member(r jsonb, agent text, plan_only boolean)
RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    disposition text;
    approved_impact jsonb;
    observed_impact jsonb;
    w uuid := (r #>> '{target,world_id}')::uuid;
    g uuid := (r #>> '{params,guild_id}')::uuid;
    c uuid := (r #>> '{target,character_id}')::uuid;
BEGIN
    IF r->>'operation' IS DISTINCT FROM 'guild.member.remove' OR r->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR (r #>> '{actor,permission}') IS DISTINCT FROM 'game.player.manage'
        OR r->>'risk_class' IS NULL OR r->>'risk_class' NOT IN ('R3','R4')
        OR jsonb_typeof(r->'dry_run') IS DISTINCT FROM 'boolean'
        OR plan_only IS NULL OR (r->>'dry_run'='true' AND NOT plan_only)
        OR jsonb_strip_nulls(r->'target') IS DISTINCT FROM jsonb_build_object('world_id',w,'character_id',c)
        OR w IS NULL OR g IS NULL OR c IS NULL THEN
        RAISE EXCEPTION 'invalid staff Guild command' USING ERRCODE='22023';
    END IF;
    disposition := game_admin_lock_effect_attempt(r,agent);
    IF disposition='conflict' THEN RAISE EXCEPTION 'conflicting Guild delivery' USING ERRCODE='OG903'; END IF;
    IF disposition='superseded' THEN RAISE EXCEPTION 'Guild delivery owner changed' USING ERRCODE='OG906'; END IF;
    IF disposition<>'registered' THEN RAISE EXCEPTION 'Guild delivery is not executable' USING ERRCODE='OG907'; END IF;
    disposition := game_admin_authorize_effect(r,jsonb_build_array(jsonb_build_object('world_id',w,'guild_id',g,'character_id',c)),true);
    IF disposition='expired' THEN RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902'; END IF;
    IF disposition<>'authorized' THEN RAISE EXCEPTION 'staff Guild authority missing' USING ERRCODE='OG907'; END IF;
    IF NOT plan_only AND (r #>> '{params,preview_digest}' IS NOT NULL OR r->>'risk_class'='R4') THEN
        approved_impact := game_adm_g12_preview_impact(r);
        IF approved_impact->>'kind' IS DISTINCT FROM 'guild_member_remove' THEN
            RAISE EXCEPTION 'Guild preview unavailable' USING ERRCODE='OG905';
        END IF;
        observed_impact := game_guild_staff_remove_member(
            w,g,c,(r->>'admin_operation_id')::uuid,sha256(convert_to(r::text,'UTF8')),
            (r #>> '{params,expected_revision}')::numeric,
            (r->>'expires_at')::timestamptz,true);
        IF observed_impact IS DISTINCT FROM approved_impact-'kind' THEN
            RAISE EXCEPTION 'Guild preview changed' USING ERRCODE='OG905';
        END IF;
    END IF;
    RETURN game_guild_staff_remove_member(
        w,g,c,(r->>'admin_operation_id')::uuid,sha256(convert_to(r::text,'UTF8')),
        (r #>> '{params,expected_revision}')::numeric,
        (r->>'expires_at')::timestamptz,plan_only);
END
$$;
REVOKE ALL ON FUNCTION game_guild_admin_remove_member(jsonb,text,boolean)
FROM PUBLIC, oteryn_game_runtime, oteryn_game_control, oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_guild_admin_remove_member(jsonb,text,boolean) TO oteryn_game_runtime;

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

-- Guild disband has one authorized transition into the native pending state.
-- Subsequent Bank and Guild batches are independently authorized GPO-0 stages.
ALTER TABLE game_guild_job_checkpoints
    DROP CONSTRAINT game_guild_job_checkpoints_reason_check,
    ADD CONSTRAINT game_guild_job_checkpoints_reason_check CHECK (reason IN (1,2,3,4)),
    ADD COLUMN staff_operation_id uuid UNIQUE REFERENCES admin_effect_jobs(job_id),
    ADD CONSTRAINT game_guild_job_staff_origin CHECK ((reason=4)=(staff_operation_id IS NOT NULL));

CREATE FUNCTION game_guild_admin_disband_snapshot(w uuid,g uuid,revision numeric, lock_rows boolean DEFAULT true) RETURNS jsonb
LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    guild game_guilds%ROWTYPE;
    members bigint;
    invitations bigint;
    balance bigint;
BEGIN
    IF lock_rows THEN
        SELECT * INTO guild FROM game_guilds WHERE guild_id=g AND world_id=w FOR UPDATE;
    ELSE
        SELECT * INTO guild FROM game_guilds WHERE guild_id=g AND world_id=w;
    END IF;
    IF NOT FOUND THEN RAISE EXCEPTION 'Guild unavailable in World' USING ERRCODE='OG901'; END IF;
    IF lock_rows AND guild.revision IS DISTINCT FROM revision THEN RAISE EXCEPTION 'Guild revision changed' USING ERRCODE='OG905'; END IF;
    IF guild.state NOT IN (1,2) OR guild.revision=18446744073709551615
        OR EXISTS (SELECT 1 FROM game_house_bids b WHERE b.guild_id=g AND b.state=1)
        OR EXISTS (SELECT 1 FROM game_house_properties p WHERE p.owner_guild_id=g)
        OR EXISTS (SELECT 1 FROM game_guild_wars war WHERE war.stake_gold IS NOT NULL AND war.state<3
            AND (war.stake_gold>0 OR (war.state=1 AND war.accepted_reset_epoch IS NULL))
            AND g IN (war.declaring_guild,war.opposing_guild)) THEN
        RAISE EXCEPTION 'Guild disband requires cleared House and War participants' USING ERRCODE='OG904';
    END IF;
    SELECT count(*) INTO members FROM (SELECT 1 FROM game_guild_members WHERE guild_id=g LIMIT 2001) bounded;
    SELECT count(*) INTO invitations FROM (SELECT 1 FROM game_guild_invitations WHERE guild_id=g LIMIT 501) bounded;
    IF members NOT BETWEEN 1 AND 2000 OR invitations>500
        OR NOT EXISTS (SELECT 1 FROM game_guild_members WHERE guild_id=g AND rank_level=1) THEN
        RAISE EXCEPTION 'Guild disband roster is invalid' USING ERRCODE='23514';
    END IF;
    IF lock_rows THEN
        SELECT b.balance INTO balance FROM game_guild_bank_balances b WHERE b.guild_id=g FOR SHARE;
    ELSE
        SELECT b.balance INTO balance FROM game_guild_bank_balances b WHERE b.guild_id=g;
    END IF;
    RETURN jsonb_build_object('guild_id',g,'previous_revision',guild.revision::text,
        'pending_revision',(guild.revision+1)::text,'members',members,'invitations',invitations,
        'guild_gold',coalesce(balance,0));
END
$$;

CREATE FUNCTION game_guild_admin_disband_inspect(r jsonb,agent text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    w uuid := (r #>> '{target,world_id}')::uuid;
    g uuid := (r #>> '{params,guild_id}')::uuid;
    disposition text;
    plan_ends timestamptz;
BEGIN
    IF r->>'operation' IS DISTINCT FROM 'guild.disband' OR r->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR r #>> '{actor,permission}' IS DISTINCT FROM 'game.player.manage'
        OR coalesce(r->>'risk_class','') NOT IN ('R3','R4') OR w IS NULL OR g IS NULL
        OR jsonb_typeof(r->'dry_run') IS DISTINCT FROM 'boolean'
        OR jsonb_strip_nulls(r->'target') IS DISTINCT FROM jsonb_build_object('world_id',w)
        OR coalesce(r #>> '{params,plan_expires_at}','') !~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$' THEN
        RAISE EXCEPTION 'invalid Guild disband request' USING ERRCODE='22023';
    END IF;
    plan_ends := (r #>> '{params,plan_expires_at}')::timestamptz;
    IF plan_ends<=clock_timestamp() THEN RAISE EXCEPTION 'Guild disband plan expired' USING ERRCODE='OG902'; END IF;
    IF plan_ends>clock_timestamp()+interval '30 minutes' THEN
        RAISE EXCEPTION 'invalid Guild disband plan window' USING ERRCODE='22023';
    END IF;
    disposition := game_admin_lock_effect_attempt(r,agent);
    IF disposition='conflict' THEN RAISE EXCEPTION 'conflicting Guild delivery' USING ERRCODE='OG903'; END IF;
    IF disposition='superseded' THEN RAISE EXCEPTION 'Guild delivery owner changed' USING ERRCODE='OG906'; END IF;
    IF disposition<>'registered' THEN RAISE EXCEPTION 'Guild delivery is not executable' USING ERRCODE='OG907'; END IF;
    disposition := game_admin_authorize_effect(r,jsonb_build_array(jsonb_build_object('world_id',w,'guild_id',g)),true);
    IF disposition='expired' THEN RAISE EXCEPTION 'staff Guild window ended' USING ERRCODE='OG902'; END IF;
    IF disposition<>'authorized' THEN RAISE EXCEPTION 'staff Guild authority missing' USING ERRCODE='OG907'; END IF;
    RETURN game_guild_admin_disband_snapshot(w,g,(r #>> '{params,expected_revision}')::numeric);
END
$$;

CREATE FUNCTION game_guild_admin_disband_event(j game_guild_job_checkpoints) RETURNS bytea
LANGUAGE sql STABLE SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT convert_to(jsonb_build_object('version',1,'source','ADMIN','action','disband',
        'admin_operation_id',(j).staff_operation_id,'guild_id',(j).guild_id,'world_id',(j).world_id,
        'previous_revision',(j).previous_revision::text,'pending_revision',(j).revision::text,
        'occurred_at_unix_ms',(j).occurred_at)::text,'UTF8')
$$;

CREATE FUNCTION game_guild_admin_disband_start(r jsonb,agent text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    g uuid := (r #>> '{params,guild_id}')::uuid;
    w uuid := (r #>> '{target,world_id}')::uuid;
    requested_job_id uuid := (r->>'admin_operation_id')::uuid;
    impact jsonb;
    receipt game_guild_job_checkpoints%ROWTYPE;
    event_payload bytea;
BEGIN
    IF r->>'operation' IS DISTINCT FROM 'guild.disband' OR r->>'dry_run' IS DISTINCT FROM 'false'
        OR game_admin_lock_effect_attempt(r,agent)<>'registered'
        OR NOT EXISTS (SELECT 1 FROM admin_effect_jobs job JOIN admin_effect_authorization_audit audit USING(request_id)
            WHERE job.job_id=requested_job_id AND job.request_id=(r->>'request_id')::uuid
              AND audit.checked_xact=pg_current_xact_id()
              AND audit.targets=jsonb_build_array(jsonb_build_object('world_id',w,'guild_id',g))) THEN
        RAISE EXCEPTION 'Guild disband job or authority is missing' USING ERRCODE='OG907';
    END IF;
    impact := game_guild_admin_disband_snapshot(w,g,(r #>> '{params,expected_revision}')::numeric);
    IF (r #>> '{params,preview_digest}' IS NOT NULL OR r->>'risk_class'='R4')
        AND game_adm_g12_preview_impact(r) IS DISTINCT FROM jsonb_build_object('kind','guild_disband','plan',impact) THEN
        RAISE EXCEPTION 'Guild disband preview changed' USING ERRCODE='OG905';
    END IF;
    INSERT INTO game_guild_job_checkpoints(guild_id,step,world_id,reason,previous_revision,revision,occurred_at,staff_operation_id)
    VALUES(g,1,w,4,(impact->>'previous_revision')::numeric,(impact->>'pending_revision')::numeric,
        floor(extract(epoch FROM transaction_timestamp())*1000)::bigint,requested_job_id)
    RETURNING * INTO receipt;
    UPDATE game_guilds SET state=3,revision=receipt.revision WHERE guild_id=g;
    event_payload := game_guild_admin_disband_event(receipt);
    INSERT INTO game_guild_job_event_outbox(guild_id,step,payload,payload_sha256)
    VALUES(g,1,event_payload,sha256(event_payload));
END
$$;

DO $migration$
DECLARE
    definition text;
    anchor text;
BEGIN
    SELECT pg_get_functiondef('game_guild_job_start_allowed()'::regprocedure) INTO STRICT definition;
    anchor := E'\n SELECT * INTO g FROM game_guilds WHERE guild_id=NEW.guild_id;';
    IF strpos(definition,anchor)=0 THEN RAISE EXCEPTION 'Guild start guard shape changed'; END IF;
    EXECUTE replace(definition,anchor,$guard$
 IF NEW.reason=4 THEN
  IF NOT EXISTS (
      SELECT 1 FROM admin_effect_jobs job JOIN admin_effect_attempts attempt USING(request_id)
      JOIN admin_effect_authorization_audit audit USING(request_id)
      JOIN game_guilds guild ON guild.guild_id=NEW.guild_id AND guild.world_id=NEW.world_id
      WHERE job.job_id=NEW.staff_operation_id AND attempt.state='pending'
        AND attempt.envelope->>'operation'='guild.disband' AND attempt.envelope->>'dry_run'='false'
        AND audit.checked_xact=pg_current_xact_id() AND audit.expires_at>clock_timestamp()
        AND audit.targets=jsonb_build_array(jsonb_build_object('world_id',NEW.world_id,'guild_id',NEW.guild_id))
        AND guild.state IN (1,2) AND guild.revision=NEW.previous_revision
        AND NEW.created_xact_id=pg_current_xact_id()
        AND NEW.occurred_at=floor(extract(epoch FROM transaction_timestamp())*1000)::bigint
  ) THEN RAISE EXCEPTION 'staff Guild start lacks its authorized job' USING ERRCODE='23514'; END IF;
  RETURN NEW;
 END IF;
 SELECT * INTO g FROM game_guilds WHERE guild_id=NEW.guild_id;
$guard$);
    SELECT pg_get_functiondef('game_guild_job_proven()'::regprocedure) INTO STRICT definition;
    anchor := E'\n IF j.reason=3 THEN';
    IF strpos(definition,anchor)=0 THEN RAISE EXCEPTION 'Guild start proof shape changed'; END IF;
    EXECUTE replace(definition,anchor,$guard$
 IF j.reason=4 THEN
  IF NOT EXISTS (SELECT 1 FROM game_guild_job_event_outbox event
      JOIN admin_effect_jobs job ON job.job_id=j.staff_operation_id
      JOIN admin_effect_attempts attempt USING(request_id)
      WHERE event.guild_id=j.guild_id AND event.step=j.step AND event.created_xact_id=pg_current_xact_id()
        AND event.payload=game_guild_admin_disband_event(j) AND attempt.state='committed') THEN
   RAISE EXCEPTION 'staff Guild start requires its native event and ADM receipt' USING ERRCODE='23514';
  END IF;
  RETURN NULL;
 END IF;
 IF j.reason=3 THEN
$guard$);
END
$migration$;
ALTER FUNCTION game_guild_job_start_allowed() SECURITY DEFINER;
ALTER FUNCTION game_guild_job_start_allowed() SET search_path=pg_catalog,public,pg_temp;
ALTER FUNCTION game_guild_job_proven() SECURITY DEFINER;
ALTER FUNCTION game_guild_job_proven() SET search_path=pg_catalog,public,pg_temp;

REVOKE ALL ON FUNCTION game_guild_admin_disband_snapshot(uuid,uuid,numeric,boolean),
    game_guild_admin_disband_event(game_guild_job_checkpoints),game_guild_admin_disband_inspect(jsonb,text),
    game_guild_admin_disband_start(jsonb,text) FROM PUBLIC,oteryn_game_runtime,oteryn_game_control,
    oteryn_game_admin_agent,oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_guild_admin_disband_inspect(jsonb,text),game_guild_admin_disband_start(jsonb,text)
    TO oteryn_game_runtime;

CREATE FUNCTION game_guild_admin_disband_stage(w uuid,g uuid) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    job uuid;
    revision text;
    next_stage admin_effect_job_stages%ROWTYPE;
    decision admin_effect_stage_decisions%ROWTYPE;
    phase text;
    observed text;
    status jsonb;
BEGIN
    SELECT j.staff_operation_id INTO job FROM game_guild_job_checkpoints j
      WHERE j.guild_id=g AND j.world_id=w AND j.step=1;
    IF job IS NULL THEN RETURN jsonb_build_object('status','native'); END IF;
    SELECT guild.revision::text INTO revision FROM game_guilds guild
      WHERE guild.guild_id=g AND guild.world_id=w AND guild.state=3 FOR UPDATE;
    IF NOT FOUND THEN RETURN jsonb_build_object('status','waiting'); END IF;
    SELECT s.* INTO next_stage FROM admin_effect_job_stages s WHERE s.job_id=job
      AND NOT EXISTS (SELECT 1 FROM admin_effect_stage_decisions committed
        WHERE committed.stage_id=s.stage_id AND committed.state='committed') ORDER BY s.position LIMIT 1;
    IF NOT FOUND THEN RETURN jsonb_build_object('status','waiting'); END IF;
    SELECT d.* INTO decision FROM admin_effect_stage_decisions d
      WHERE d.stage_id=next_stage.stage_id AND d.state='pending' ORDER BY d.revision DESC LIMIT 1;
    IF NOT FOUND THEN RETURN jsonb_build_object('status','waiting'); END IF;
    phase := CASE
      WHEN NOT EXISTS (SELECT 1 FROM game_guild_bank_operations b WHERE b.guild_id=g AND b.kind='GUILD_DISBAND_PAYOUT')
        THEN 'guild.disband.payout'
      WHEN EXISTS (SELECT 1 FROM game_guild_members m WHERE m.guild_id=g AND m.rank_level<>1)
        THEN 'guild.disband.members'
      WHEN EXISTS (SELECT 1 FROM game_guild_invitations i WHERE i.guild_id=g)
        THEN 'guild.disband.invitations'
      ELSE 'guild.disband.finalize' END;
    -- All four fields use a closed alphabet. This is the RFC 8785 JSON string
    -- array used by GuildDisbandParams::plan, without whitespace.
    observed := translate(rtrim(encode(sha256(convert_to(format('["%s","%s","%s","%s"]',w,g,revision,phase),
      'UTF8')),'base64'),'='),'+/','-_');
    status := game_admin_begin_effect_stage(next_stage.stage_id,decision.revision,decision.agent_id,
      decision.owner_epoch,next_stage.stage->>'operation',observed);
    IF status->>'status'='authorized' THEN
        RETURN jsonb_build_object('status','authorized','stage_id',next_stage.stage_id,'decision',decision.revision);
    END IF;
    RETURN jsonb_build_object('status','waiting');
END
$$;

CREATE FUNCTION game_guild_admin_disband_stage_write() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    job uuid;
    phase text;
BEGIN
    IF TG_TABLE_NAME='game_guild_bank_operations' THEN
        IF NEW.kind<>'GUILD_DISBAND_PAYOUT' THEN RETURN NEW; END IF;
        phase := 'guild.disband.payout';
    ELSE
        phase := CASE NEW.phase WHEN 4 THEN 'guild.disband.members' WHEN 5 THEN 'guild.disband.invitations'
            WHEN 6 THEN 'guild.disband.finalize' END;
    END IF;
    SELECT j.staff_operation_id INTO job FROM game_guild_job_checkpoints j WHERE j.guild_id=NEW.guild_id AND j.step=1;
    IF job IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM admin_effect_job_stages s JOIN admin_effect_stage_decisions d USING(stage_id)
        WHERE s.job_id=job AND s.stage->>'operation'=phase AND d.authorized_xact=pg_current_xact_id()
          AND d.state='pending' AND d.expires_at>clock_timestamp()
    ) THEN
        RAISE EXCEPTION 'staff Guild effect requires the current authorized stage' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_guild_admin_disband_payout_stage BEFORE INSERT ON game_guild_bank_operations
    FOR EACH ROW EXECUTE FUNCTION game_guild_admin_disband_stage_write();
CREATE TRIGGER game_guild_admin_disband_cleanup_stage BEFORE INSERT ON game_guild_disband_steps
    FOR EACH ROW EXECUTE FUNCTION game_guild_admin_disband_stage_write();
REVOKE ALL ON FUNCTION game_guild_admin_disband_stage(uuid,uuid),game_guild_admin_disband_stage_write()
    FROM PUBLIC,oteryn_game_runtime,oteryn_game_control,oteryn_game_admin_agent,oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_guild_admin_disband_stage(uuid,uuid) TO oteryn_game_runtime;

-- A House job is admitted without changing tenure, sale or item custody. The
-- native worker claims the first separately authorized stage before freezing.
CREATE TABLE game_house_admin_jobs (
    job_id uuid PRIMARY KEY REFERENCES admin_effect_jobs(job_id),
    disposition_id uuid NOT NULL UNIQUE CHECK(game_character_is_uuid_v7(disposition_id)),
    world_id uuid NOT NULL,
    house_key text NOT NULL,
    operation text NOT NULL CHECK(operation IN ('house.evict','house.reset','house.transfer')),
    impact jsonb NOT NULL,
    FOREIGN KEY(world_id,house_key) REFERENCES game_house_properties
);
CREATE INDEX game_house_admin_jobs_world_house ON game_house_admin_jobs(world_id,house_key);
REVOKE ALL ON game_house_admin_jobs FROM PUBLIC,oteryn_game_runtime,oteryn_game_control,
    oteryn_game_admin_agent,oteryn_game_admin_read;
CREATE TRIGGER game_house_admin_job_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON game_house_admin_jobs
    FOR EACH STATEMENT EXECUTE FUNCTION game_guild_rows_immutable();

CREATE FUNCTION game_house_admin_inspect(r jsonb,agent text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    w uuid := (r #>> '{target,world_id}')::uuid;
    h text := r #>> '{params,house_key}';
    sale uuid := (r #>> '{params,offer_id}')::uuid;
    disposition text;
    plan_ends timestamptz;
    impact jsonb;
    resolved jsonb;
    recipient uuid;
BEGIN
    IF coalesce(r->>'operation','') NOT IN ('house.evict','house.reset','house.transfer')
        OR r->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR r #>> '{actor,permission}' IS DISTINCT FROM 'game.player.manage'
        OR coalesce(r->>'risk_class','') NOT IN ('R3','R4') OR w IS NULL OR NOT game_house_scope_key_valid(h)
        OR (r->>'operation'='house.transfer') IS DISTINCT FROM (sale IS NOT NULL)
        OR jsonb_typeof(r->'dry_run') IS DISTINCT FROM 'boolean'
        OR jsonb_strip_nulls(r->'target') IS DISTINCT FROM jsonb_build_object('world_id',w)
        OR coalesce(r #>> '{params,plan_expires_at}','') !~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$' THEN
        RAISE EXCEPTION 'invalid House moderation request' USING ERRCODE='22023';
    END IF;
    plan_ends := (r #>> '{params,plan_expires_at}')::timestamptz;
    IF plan_ends<=clock_timestamp() THEN RAISE EXCEPTION 'House plan expired' USING ERRCODE='OH902'; END IF;
    IF plan_ends>clock_timestamp()+interval '30 minutes' THEN
        RAISE EXCEPTION 'invalid House plan window' USING ERRCODE='22023';
    END IF;
    disposition := game_admin_lock_effect_attempt(r,agent);
    IF disposition='conflict' THEN RAISE EXCEPTION 'conflicting House delivery' USING ERRCODE='OH903'; END IF;
    IF disposition='superseded' THEN RAISE EXCEPTION 'House delivery owner changed' USING ERRCODE='OH906'; END IF;
    IF disposition<>'registered' THEN RAISE EXCEPTION 'House delivery is not executable' USING ERRCODE='OH907'; END IF;
    resolved := jsonb_build_object('world_id',w,'house_key',h);
    IF sale IS NOT NULL THEN
        SELECT offer.recipient INTO recipient FROM game_house_sale_offers offer
        WHERE offer.offer_id=sale AND offer.world_id=w AND offer.house_key=h;
        IF NOT FOUND THEN RAISE EXCEPTION 'House offer unavailable in World' USING ERRCODE='OH901'; END IF;
        resolved := resolved||jsonb_build_object('character_id',recipient);
    END IF;
    disposition := game_admin_authorize_effect(r,jsonb_build_array(resolved),true);
    IF disposition='expired' THEN RAISE EXCEPTION 'staff House window ended' USING ERRCODE='OH902'; END IF;
    IF disposition<>'authorized' THEN RAISE EXCEPTION 'staff House authority missing' USING ERRCODE='OH907'; END IF;
    impact := game_house_staff_disposition_snapshot(w,h,(r #>> '{params,expected_revision}')::numeric,sale);
    IF (impact->>'drain_batches')::integer NOT BETWEEN 1 AND 20 THEN
        RAISE EXCEPTION 'House exceeds the native bounded disposition plan' USING ERRCODE='54000';
    END IF;
    RETURN impact;
END
$$;

CREATE FUNCTION game_house_admin_start(r jsonb,agent text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    h text := r #>> '{params,house_key}';
    w uuid := (r #>> '{target,world_id}')::uuid;
    requested_job_id uuid := (r->>'admin_operation_id')::uuid;
    sale uuid := (r #>> '{params,offer_id}')::uuid;
    impact jsonb;
    expected_targets jsonb;
    native_id uuid;
BEGIN
    IF coalesce(r->>'operation','') NOT IN ('house.evict','house.reset','house.transfer')
        OR r->>'dry_run' IS DISTINCT FROM 'false' OR game_admin_lock_effect_attempt(r,agent)<>'registered' THEN
        RAISE EXCEPTION 'House job or authority is missing' USING ERRCODE='OH907';
    END IF;
    impact := game_house_staff_disposition_snapshot(w,h,(r #>> '{params,expected_revision}')::numeric,sale);
    expected_targets := jsonb_build_object('world_id',w,'house_key',h);
    IF sale IS NOT NULL THEN
        expected_targets := expected_targets||jsonb_build_object('character_id',impact #>> '{sale,recipient}');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM admin_effect_jobs job JOIN admin_effect_authorization_audit audit USING(request_id)
            WHERE job.job_id=requested_job_id AND job.request_id=(r->>'request_id')::uuid
              AND audit.checked_xact=pg_current_xact_id() AND audit.targets=jsonb_build_array(expected_targets)) THEN
        RAISE EXCEPTION 'House job or scope is missing' USING ERRCODE='OH907';
    END IF;
    IF (r #>> '{params,preview_digest}' IS NOT NULL OR r->>'risk_class'='R4')
        AND game_adm_g12_preview_impact(r) IS DISTINCT FROM jsonb_build_object('kind',replace(r->>'operation','.','_'),'plan',impact) THEN
        RAISE EXCEPTION 'House moderation preview changed' USING ERRCODE='OH905';
    END IF;
    IF (impact->>'drain_batches')::integer NOT BETWEEN 1 AND 20 OR EXISTS (
        SELECT 1 FROM game_house_admin_jobs other JOIN admin_effect_jobs j USING(job_id)
        WHERE other.world_id=w AND other.house_key=h AND j.expires_at>clock_timestamp()
          AND NOT EXISTS (SELECT 1 FROM game_house_dispositions prior
              WHERE prior.operation_id=other.disposition_id AND prior.released_at IS NOT NULL)
      ) THEN
        RAISE EXCEPTION 'House moderation plan conflicts with active work' USING ERRCODE='OH904';
    END IF;
    IF sale IS NULL THEN
        native_id := requested_job_id;
    ELSE
        SELECT disposition INTO STRICT native_id FROM game_house_sale_offers WHERE offer_id=sale;
    END IF;
    INSERT INTO game_house_admin_jobs VALUES (requested_job_id,native_id,w,h,r->>'operation',impact);
END
$$;

CREATE FUNCTION game_house_admin_candidates(w uuid) RETURNS SETOF text
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT h.disposition_id::text FROM game_house_admin_jobs h
    JOIN admin_effect_jobs j USING(job_id) JOIN admin_effect_attempts attempt USING(request_id)
    WHERE h.world_id=w AND attempt.state='committed'
       AND NOT EXISTS (SELECT 1 FROM game_house_dispositions disposition
            WHERE disposition.operation_id=h.disposition_id AND disposition.released_at IS NOT NULL)
       AND EXISTS (SELECT 1 FROM admin_effect_job_stages stage JOIN admin_effect_stage_decisions decision USING(stage_id)
            WHERE stage.job_id=j.job_id AND decision.state='pending')
    ORDER BY h.disposition_id LIMIT 100
$$;

CREATE FUNCTION game_house_admin_stage(w uuid, op uuid) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    link game_house_admin_jobs%ROWTYPE;
    next_stage admin_effect_job_stages%ROWTYPE;
    decision admin_effect_stage_decisions%ROWTYPE;
    original game_house_dispositions%ROWTYPE;
    property game_house_properties%ROWTYPE;
    current_impact jsonb;
    observed text;
    phase text;
    status jsonb;
    now_ms bigint;
    final_position integer;
BEGIN
    SELECT * INTO link FROM game_house_admin_jobs h WHERE h.world_id=w AND h.disposition_id=op;
    IF NOT FOUND THEN RETURN jsonb_build_object('status','native'); END IF;
    SELECT s.* INTO next_stage FROM admin_effect_job_stages s WHERE s.job_id=link.job_id
        AND NOT EXISTS (SELECT 1 FROM admin_effect_stage_decisions committed
            WHERE committed.stage_id=s.stage_id AND committed.state='committed') ORDER BY s.position LIMIT 1;
    IF NOT FOUND THEN RETURN jsonb_build_object('status','waiting'); END IF;
    SELECT d.* INTO decision FROM admin_effect_stage_decisions d
        WHERE d.stage_id=next_stage.stage_id AND d.state='pending' ORDER BY d.revision DESC LIMIT 1;
    IF NOT FOUND THEN
        IF link.operation='house.transfer' AND EXISTS (
          SELECT 1 FROM admin_effect_jobs j WHERE j.job_id=link.job_id AND j.expires_at<=clock_timestamp()) THEN
            RETURN jsonb_build_object('status','native');
        END IF;
        RETURN jsonb_build_object('status','waiting');
    END IF;
    -- Keep the existing sale advisory/participant and native handoff order.
    PERFORM game_house_sale_prelock(op);
    LOCK TABLE game_house_scope_handoffs IN SHARE ROW EXCLUSIVE MODE;
    PERFORM 1 FROM game_character_roots r WHERE r.character_id IN (
        SELECT (link.impact->>'owner_character_id')::uuid
        UNION SELECT source.reclaim_subject_character_id
        FROM game_house_disposition_container_sources(w,link.house_key) source ORDER BY 1 LIMIT 2001
    ) ORDER BY r.character_id FOR UPDATE;
    PERFORM 1 FROM game_house_ownership a WHERE a.world_id=w AND a.house_key=link.house_key FOR UPDATE;
    SELECT * INTO property FROM game_house_properties p WHERE p.world_id=w AND p.house_key=link.house_key FOR UPDATE;
    IF EXISTS (SELECT 1 FROM game_durability_reconnect_sessions session WHERE session.world_id=w
        AND session.runtime_scope_kind=2 AND session.runtime_scope_house_key=link.house_key AND session.session_state IN(1,2))
        OR EXISTS (SELECT 1 FROM game_house_scope_handoffs handoff WHERE handoff.world_id=w
            AND handoff.house_key=link.house_key AND handoff.state IN(1,2)) THEN
        RETURN jsonb_build_object('status','waiting');
    END IF;
    IF next_stage.position=1 THEN
        BEGIN
            current_impact := game_house_staff_disposition_snapshot(w,link.house_key,
                (link.impact->>'revision')::numeric,(link.impact #>> '{sale,offer_id}')::uuid);
        EXCEPTION WHEN SQLSTATE 'OH901' OR SQLSTATE 'OH904' OR SQLSTATE 'OH905' OR program_limit_exceeded THEN
            current_impact := NULL;
        END;
        phase := 'house.disposition.freeze';
    ELSE
        SELECT * INTO original FROM game_house_dispositions WHERE operation_id=op FOR UPDATE;
        IF FOUND AND original.state=2 AND original.released_at IS NULL
            AND (property.owner_character_id::text,property.ownership_generation::text,property.revision::text,
                 property.acl_revision::text)=(link.impact->>'owner_character_id',link.impact->>'ownership_generation',
                 link.impact->>'revision',link.impact->>'acl_revision')
            AND next_stage.position-2=(SELECT coalesce(max(step_number),0) FROM game_house_disposition_steps
                WHERE operation_id=op) THEN
            current_impact := link.impact;
        END IF;
        phase := 'house.disposition.drain';
    END IF;
    observed := CASE WHEN current_impact=link.impact THEN
        translate(rtrim(encode(sha256(convert_to(format('["%s","%s","%s","%s","%s","%s"]', w,link.house_key,
            link.impact->>'revision',link.impact->>'contents_digest',phase,next_stage.position-1),'UTF8')),'base64'),'='),'+/','-_') END;
    status := game_admin_begin_effect_stage(next_stage.stage_id,decision.revision,decision.agent_id,
        decision.owner_epoch,phase,observed);
    IF status->>'status' IS DISTINCT FROM 'authorized' THEN
        RETURN jsonb_build_object('status','waiting');
    END IF;
    IF next_stage.position=1 AND link.operation<>'house.transfer' THEN
        now_ms := floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
        INSERT INTO game_house_dispositions(operation_id,world_id,house_key,owner_character_id,ownership_revision,
            state,noticed_at,due_at,cause)
        VALUES(op,w,link.house_key,(link.impact->>'owner_character_id')::uuid,
            (link.impact->>'ownership_generation')::numeric,1,now_ms,now_ms,'EVICTION');
    END IF;
    SELECT max(s.position) INTO final_position FROM admin_effect_job_stages s WHERE s.job_id=link.job_id;
    RETURN jsonb_build_object('status','authorized','stage_id',next_stage.stage_id,'decision',decision.revision,
        'release',next_stage.position=final_position,'reset',link.operation='house.reset');
END
$$;

CREATE FUNCTION game_house_admin_stage_allowed(op uuid, phase text) RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM game_house_admin_jobs h JOIN admin_effect_job_stages stage USING(job_id)
        JOIN admin_effect_stage_decisions decision USING(stage_id)
        WHERE h.disposition_id=op AND stage.stage->>'operation'=phase
          AND decision.authorized_xact=pg_current_xact_id() AND decision.state='pending'
          AND decision.expires_at>statement_timestamp())
$$;

CREATE FUNCTION game_house_admin_disposition_write() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    link game_house_admin_jobs%ROWTYPE;
    phase text;
BEGIN
    SELECT * INTO link FROM game_house_admin_jobs h WHERE h.disposition_id=NEW.operation_id;
    IF NOT FOUND OR (link.operation='house.transfer' AND EXISTS (SELECT 1 FROM admin_effect_jobs j
        WHERE j.job_id=link.job_id AND j.expires_at<=clock_timestamp())) THEN
        RETURN NEW;
    END IF;
    phase := CASE WHEN TG_OP='INSERT' OR NEW.state=2 THEN 'house.disposition.freeze' ELSE 'house.disposition.drain' END;
    IF NOT game_house_admin_stage_allowed(NEW.operation_id,phase) THEN
        RAISE EXCEPTION 'staff House effect requires its authorized stage' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_house_admin_disposition_write BEFORE INSERT OR UPDATE ON game_house_dispositions
    FOR EACH ROW EXECUTE FUNCTION game_house_admin_disposition_write();

-- A native batch can move items without updating the disposition header.
-- Check the signed stage ordinal at the step insert as well as at release.
CREATE FUNCTION game_house_admin_disposition_step_write() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    link game_house_admin_jobs%ROWTYPE;
BEGIN
    SELECT * INTO link FROM game_house_admin_jobs h WHERE h.disposition_id=NEW.operation_id;
    IF NOT FOUND OR (link.operation='house.transfer' AND EXISTS (SELECT 1 FROM admin_effect_jobs j
        WHERE j.job_id=link.job_id AND j.expires_at<=clock_timestamp())) THEN
        RETURN NEW;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM admin_effect_job_stages stage
        JOIN admin_effect_stage_decisions decision USING(stage_id)
        WHERE stage.job_id=link.job_id AND stage.position=NEW.step_number+1
          AND stage.stage->>'operation'='house.disposition.drain'
          AND stage.stage #>> '{params,step}'=NEW.step_number::text
          AND decision.authorized_xact=pg_current_xact_id() AND decision.state='pending'
          AND decision.expires_at>clock_timestamp()) THEN
        RAISE EXCEPTION 'staff House custody requires the exact current drain stage' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_house_admin_disposition_step_write BEFORE INSERT ON game_house_disposition_steps
    FOR EACH ROW EXECUTE FUNCTION game_house_admin_disposition_step_write();

CREATE FUNCTION game_house_admin_reset_release(op uuid) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    d game_house_dispositions%ROWTYPE;
    p game_house_properties%ROWTYPE;
    now_ms bigint;
BEGIN
    IF NOT game_house_admin_stage_allowed(op,'house.disposition.drain') OR NOT EXISTS (
        SELECT 1 FROM game_house_admin_jobs WHERE disposition_id=op AND operation='house.reset') THEN
        RAISE EXCEPTION 'House reset lacks its current moderation stage' USING ERRCODE='23514';
    END IF;
    SELECT * INTO STRICT d FROM game_house_dispositions WHERE operation_id=op FOR UPDATE;
    SELECT * INTO STRICT p FROM game_house_properties WHERE world_id=d.world_id AND house_key=d.house_key FOR UPDATE;
    IF d.state<>3 OR d.released_at IS NOT NULL OR d.written_xact_id<>pg_current_xact_id()
      OR p.state<>3 OR (p.owner_character_id,p.ownership_generation) IS DISTINCT FROM (d.owner_character_id,d.ownership_revision)
      OR EXISTS (SELECT 1 FROM game_item_house_interior_locations l WHERE l.world_id=d.world_id AND l.house_key=d.house_key)
      OR NOT EXISTS (SELECT 1 FROM game_house_disposition_audit_outbox a WHERE a.operation_id=op
                    AND a.written_xact_id=pg_current_xact_id()) THEN
        RETURN false;
    END IF;
    DELETE FROM game_house_acl_entries WHERE world_id=d.world_id AND house_key=d.house_key;
    DELETE FROM game_house_acl WHERE world_id=d.world_id AND house_key=d.house_key;
    DELETE FROM game_house_editors WHERE world_id=d.world_id AND house_key=d.house_key;
    UPDATE game_house_properties SET revision=revision+1,acl_revision=acl_revision+1
        WHERE world_id=d.world_id AND house_key=d.house_key;
    now_ms := floor(extract(epoch FROM clock_timestamp())*1000)::bigint;
    UPDATE game_house_dispositions SET released_at=greatest(now_ms,d.drained_at) WHERE operation_id=op;
    RETURN true;
END
$$;

CREATE FUNCTION game_house_admin_complete_stage(op uuid, stage_id uuid, revision bigint) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    link game_house_admin_jobs%ROWTYPE;
    native game_house_dispositions%ROWTYPE;
    position integer;
    outcome text;
BEGIN
    SELECT * INTO STRICT link FROM game_house_admin_jobs h WHERE h.disposition_id=op;
    SELECT * INTO STRICT native FROM game_house_dispositions d WHERE d.operation_id=op;
    SELECT stage.position INTO STRICT position FROM admin_effect_job_stages stage
        WHERE stage.stage_id=game_house_admin_complete_stage.stage_id AND stage.job_id=link.job_id;
    IF NOT EXISTS (SELECT 1 FROM game_house_disposition_audit_outbox a
        WHERE a.operation_id=op AND a.written_xact_id=pg_current_xact_id()) THEN
        RETURN false;
    END IF;
    IF position=1 AND native.state=2 AND native.written_xact_id=pg_current_xact_id() THEN
        outcome := 'frozen';
    ELSIF position=(link.impact->>'drain_batches')::integer+1 AND native.state=3
        AND native.released_at IS NOT NULL AND native.written_xact_id=pg_current_xact_id() THEN
        outcome := CASE link.operation WHEN 'house.evict' THEN 'evicted' WHEN 'house.reset' THEN 'reset' ELSE 'transferred' END;
    ELSIF position BETWEEN 2 AND (link.impact->>'drain_batches')::integer AND native.state=2
        AND EXISTS (SELECT 1 FROM game_house_disposition_steps s WHERE s.operation_id=op
            AND s.step_number=position-1 AND s.written_xact_id=pg_current_xact_id()) THEN
        outcome := 'drained_batch';
    ELSE
        RETURN false;
    END IF;
    RETURN game_admin_commit_effect_stage(stage_id,revision,jsonb_build_object('source','ADMIN',
        'operation_id',link.job_id,'house_key',link.house_key,'outcome',outcome,'disposition_id',op,'step',position-1)) IS NOT NULL;
END
$$;

-- The same custody event proves the ACL deletions for eviction and reset.
-- Sale continues to use the existing consent, payment and handover proof.
DO $migration$
DECLARE definition text; anchor text := E'\n w:=CASE WHEN TG_OP=';
BEGIN
    SELECT pg_get_functiondef('game_house_management_acl_proven()'::regprocedure) INTO STRICT definition;
    IF strpos(definition,anchor)=0 THEN RAISE EXCEPTION 'House ACL completion guard shape changed'; END IF;
    EXECUTE replace(definition,anchor,$guard$
 IF TG_OP='DELETE' AND EXISTS (
   SELECT 1 FROM game_house_admin_jobs h JOIN game_house_dispositions d ON d.operation_id=h.disposition_id
   JOIN admin_effect_job_stages stage USING(job_id) JOIN admin_effect_stage_decisions decision USING(stage_id)
   JOIN game_house_properties p ON p.world_id=h.world_id AND p.house_key=h.house_key
   WHERE h.world_id=OLD.world_id AND h.house_key=OLD.house_key AND h.operation IN ('house.evict','house.reset')
     AND d.state=3 AND d.released_at IS NOT NULL AND d.written_xact_id=pg_current_xact_id()
     AND stage.position=(h.impact->>'drain_batches')::integer+1 AND decision.state='committed' AND decision.authorized_xact=pg_current_xact_id()
     AND (p.state,p.ownership_generation)=(CASE h.operation WHEN 'house.reset' THEN 3 ELSE 1 END,
         d.ownership_revision+CASE h.operation WHEN 'house.reset' THEN 0 ELSE 1 END)
 ) THEN RETURN NULL; END IF;
 w:=CASE WHEN TG_OP=$guard$);
END
$migration$;
ALTER FUNCTION game_house_management_acl_proven() SECURITY DEFINER;
ALTER FUNCTION game_house_management_acl_proven() SET search_path=pg_catalog,public,pg_temp;

REVOKE ALL ON FUNCTION game_house_admin_inspect(jsonb,text),game_house_admin_start(jsonb,text),
    game_house_admin_candidates(uuid),game_house_admin_stage(uuid,uuid),game_house_admin_stage_allowed(uuid,text),
    game_house_admin_disposition_write(),game_house_admin_disposition_step_write(),
    game_house_admin_reset_release(uuid),game_house_admin_complete_stage(uuid,uuid,bigint)
    FROM PUBLIC,oteryn_game_runtime,oteryn_game_control,oteryn_game_admin_agent,oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_house_admin_inspect(jsonb,text),game_house_admin_start(jsonb,text),
    game_house_admin_candidates(uuid),game_house_admin_stage(uuid,uuid),
    game_house_admin_reset_release(uuid),game_house_admin_complete_stage(uuid,uuid,bigint) TO oteryn_game_runtime;

-- ADM planning reads execute in the Agent's read-only transaction. Mutations
-- must reread the same native projections with owner locks before admission.
CREATE FUNCTION game_guild_admin_plan_read(w uuid,g uuid) RETURNS jsonb
LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT game_guild_admin_disband_snapshot(w,g,NULL,false)
$$;
CREATE FUNCTION game_house_admin_plan_read(w uuid,h text,sale uuid) RETURNS jsonb
LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT game_house_staff_disposition_snapshot(w,h,NULL,sale,false)
$$;
REVOKE ALL ON FUNCTION game_guild_admin_plan_read(uuid,uuid),game_house_admin_plan_read(uuid,text,uuid)
    FROM PUBLIC,oteryn_game_runtime,oteryn_game_control,oteryn_game_admin_agent,oteryn_game_admin_read;
GRANT EXECUTE ON FUNCTION game_guild_admin_plan_read(uuid,uuid),game_house_admin_plan_read(uuid,text,uuid)
    TO oteryn_game_admin_read;
