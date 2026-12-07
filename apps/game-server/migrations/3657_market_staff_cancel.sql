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
