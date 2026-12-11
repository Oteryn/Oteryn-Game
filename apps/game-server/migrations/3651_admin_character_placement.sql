-- Game control owns environment policy and one-use placement capacity permits.
-- Platform Wallet and entitlement identifiers never enter this database.
CREATE TABLE game_character_placement_policy (
    singleton boolean PRIMARY KEY CHECK (singleton),
    environment text CHECK (environment IN ('test', 'pre-production', 'staging')),
    revision numeric(20,0) NOT NULL CHECK (revision BETWEEN 0 AND 18446744073709551615),
    owner_consent boolean NOT NULL,
    staff_repair boolean NOT NULL,
    CHECK (environment IS NOT NULL OR (NOT owner_consent AND NOT staff_repair))
);
INSERT INTO game_character_placement_policy VALUES (true, NULL, 0, false, false);

CREATE FUNCTION game_character_replace_placement_policy(
    p_environment text, p_revision numeric, p_owner_consent boolean, p_staff_repair boolean
) RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    UPDATE public.game_character_placement_policy SET environment=p_environment, revision=p_revision,
        owner_consent=p_owner_consent, staff_repair=p_staff_repair
    WHERE singleton AND revision < p_revision AND p_revision = trunc(p_revision)
        AND p_environment IN ('test','pre-production','staging')
        AND (environment IS NULL OR environment=p_environment);
    RETURN FOUND;
END $$;

CREATE FUNCTION game_character_lock_placement_policy(p_revision numeric, p_profile text)
RETURNS boolean LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS (
        SELECT FROM public.game_character_placement_policy
        WHERE singleton AND environment IS NOT NULL AND revision=p_revision
          AND CASE p_profile WHEN 'owner_consent' THEN owner_consent WHEN 'staff_repair' THEN staff_repair ELSE false END
        FOR SHARE
    )
$$;
REVOKE ALL ON game_character_placement_policy FROM PUBLIC;
REVOKE ALL ON FUNCTION game_character_replace_placement_policy(text,numeric,boolean,boolean),
    game_character_lock_placement_policy(numeric,text) FROM PUBLIC;
GRANT SELECT ON game_character_placement_policy TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_character_replace_placement_policy(text,numeric,boolean,boolean) TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_character_lock_placement_policy(numeric,text) TO oteryn_game_runtime;

CREATE TABLE game_character_placement_reservations (
    reservation_ref uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(reservation_ref)),
    operation_id uuid UNIQUE NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    intent_digest text NOT NULL CHECK (intent_digest ~ '^[a-zA-Z0-9_-]{43}$'),
    account_id uuid NOT NULL CHECK (game_character_is_uuid_v7(account_id)),
    character_id uuid NOT NULL CHECK (game_character_is_uuid_v7(character_id)),
    from_world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(from_world_id)),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    from_channel_id uuid CHECK (game_character_is_uuid_v7(from_channel_id)),
    channel_id uuid CHECK (game_character_is_uuid_v7(channel_id)),
    policy_revision numeric(20,0) NOT NULL CHECK (policy_revision > 0),
    recovery_generation numeric(20,0) NOT NULL CHECK (recovery_generation > 0),
    expires_at timestamptz NOT NULL CHECK (isfinite(expires_at)),
    CHECK ((from_world_id <> world_id AND from_channel_id IS NULL AND channel_id IS NULL)
        OR (from_world_id = world_id AND from_channel_id IS NOT NULL AND channel_id IS NOT NULL
            AND from_channel_id <> channel_id))
);
REVOKE ALL ON game_character_placement_reservations FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_placement_reservations TO oteryn_game_control;
GRANT SELECT ON game_character_placement_reservations TO oteryn_game_runtime;

CREATE TABLE game_character_placement_commits (
    operation_id uuid PRIMARY KEY REFERENCES admin_node_receipts(operation_id) DEFERRABLE INITIALLY DEFERRED,
    reservation_ref uuid UNIQUE NOT NULL REFERENCES game_character_placement_reservations(reservation_ref),
    old_revision numeric(20,0) NOT NULL CHECK (old_revision > 0),
    new_revision numeric(20,0) NOT NULL CHECK (new_revision = old_revision + 1),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id()
);
REVOKE ALL ON game_character_placement_commits FROM PUBLIC;
GRANT SELECT ON game_character_placement_commits TO oteryn_game_control;
GRANT SELECT, INSERT(operation_id,reservation_ref,old_revision,new_revision)
    ON game_character_placement_commits TO oteryn_game_runtime;


-- A restore may remove every row for an already published ADM command. The
-- current Game control owner may seal an expired, authenticated original
-- delivery only after the recovered cut and the Game clock both pass expiry.
CREATE TABLE game_character_placement_recovery_stops (
    operation_id uuid PRIMARY KEY,
    request_id uuid UNIQUE NOT NULL,
    issuer text NOT NULL,
    intent_digest text NOT NULL,
    closed_at timestamptz NOT NULL,
    ledger_id uuid UNIQUE NOT NULL,
    recovery_generation numeric(20,0) NOT NULL REFERENCES game_character_recovery_admissions
);
REVOKE ALL ON game_character_placement_recovery_stops FROM PUBLIC;
GRANT SELECT ON game_character_placement_recovery_stops TO oteryn_game_control;


-- The journal's command binding adds the execution mode and approved preview
-- to the permit's intent. Both digests are URL-safe SHA-256 values, so their
-- JSON string representations need no escaping in the canonical command tuple.
CREATE FUNCTION game_character_placement_command_digest(p_intent text,p_preview text)
RETURNS text LANGUAGE sql IMMUTABLE STRICT SET search_path=pg_catalog AS $$
    SELECT translate(encode(sha256(convert_to(format(
        '["oteryn.adm-effect-command.v1","%s",false,"%s"]', p_intent, p_preview), 'UTF8')), 'base64'), '+/=', '-_')
    WHERE p_intent ~ '^[A-Za-z0-9_-]{43}$' AND p_preview ~ '^[A-Za-z0-9_-]{43}$'
$$;
REVOKE ALL ON FUNCTION game_character_placement_command_digest(text,text) FROM PUBLIC;

-- A published placement has one executable delivery. A durable no-effect
-- receipt seals its logical intent as well as its original route attempt.
CREATE FUNCTION game_character_placement_has_closed_attempt(p_operation uuid,p_digest text)
RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS (
        SELECT FROM public.admin_effect_attempts a
        JOIN public.admin_effect_commands c USING(operation_id)
        WHERE a.operation_id=p_operation AND c.intent_digest=public.game_character_placement_command_digest(
            p_digest,a.envelope #>> '{params,preview_digest}') AND a.state='no_effect'
          AND a.envelope->>'operation'='character.transfer.placement'
          AND a.envelope->>'dry_run'='false'
    ) OR EXISTS (SELECT FROM public.game_character_placement_recovery_stops s WHERE s.operation_id=p_operation)
$$;
REVOKE ALL ON FUNCTION game_character_placement_has_closed_attempt(uuid,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_character_placement_has_closed_attempt(uuid,text) TO oteryn_game_runtime;

-- World placement uses the same transition, cooldown, Store rekey and
-- admission rebind machinery as the Character Service. Each writer keeps
-- its own closed receipt and a deferred FK to that exact operation.
ALTER TABLE game_character_world_transfers
    ADD COLUMN admin_placement boolean NOT NULL DEFAULT false,
    ADD COLUMN native_operation_id uuid GENERATED ALWAYS AS
        (CASE WHEN NOT admin_placement THEN operation_id END) STORED,
    ADD COLUMN placement_operation_id uuid GENERATED ALWAYS AS
        (CASE WHEN admin_placement THEN operation_id END) STORED,
    DROP CONSTRAINT game_character_world_transfers_operation_id_fkey,
    ADD FOREIGN KEY(native_operation_id) REFERENCES game_character_service_receipts(operation_id)
        DEFERRABLE INITIALLY DEFERRED,
    ADD FOREIGN KEY(placement_operation_id) REFERENCES game_character_placement_commits(operation_id)
        DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE game_character_channel_transfers (
    LIKE game_character_service_changes INCLUDING DEFAULTS,
    world_id uuid NOT NULL,
    from_channel_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    PRIMARY KEY(character_id,new_revision),
    UNIQUE(operation_id),
    FOREIGN KEY(character_id) REFERENCES game_character_roots(character_id),
    FOREIGN KEY(operation_id) REFERENCES game_character_placement_commits(operation_id)
        DEFERRABLE INITIALLY DEFERRED,
    CHECK(operation_id IS NOT NULL AND purpose='CHANNEL_TRANSFER'),
    CHECK(new_revision=old_revision+1 AND occurred_at>0),
    CHECK(old_name=new_name AND old_lifecycle=1 AND new_lifecycle=1),
    CHECK(from_channel_id<>channel_id)
);
REVOKE ALL ON game_character_channel_transfers FROM PUBLIC;
GRANT SELECT ON game_character_channel_transfers TO oteryn_game_control;
GRANT SELECT, INSERT ON game_character_channel_transfers TO oteryn_game_runtime;
CREATE TRIGGER game_character_channel_transfer_capture BEFORE INSERT ON game_character_channel_transfers
    FOR EACH ROW EXECUTE FUNCTION game_character_service_transition_capture();
CREATE TRIGGER game_character_channel_transfer_immutable BEFORE UPDATE OR DELETE ON game_character_channel_transfers
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_character_channel_transfer_no_truncate BEFORE TRUNCATE ON game_character_channel_transfers
    EXECUTE FUNCTION game_character_reject_truncate();
CREATE TRIGGER game_character_channel_transfer_progression AFTER INSERT ON game_character_channel_transfers
    FOR EACH ROW EXECUTE FUNCTION game_character_service_transition_progression();

CREATE TABLE game_character_pending_channel_placements (
    character_id uuid PRIMARY KEY REFERENCES game_character_roots(character_id),
    operation_id uuid UNIQUE NOT NULL REFERENCES game_character_channel_transfers(operation_id)
);
REVOKE ALL ON game_character_pending_channel_placements FROM PUBLIC;
GRANT SELECT ON game_character_pending_channel_placements TO oteryn_game_control;
GRANT SELECT, INSERT ON game_character_pending_channel_placements TO oteryn_game_runtime;

-- Admission consumes the committed routing choice only if the destination
-- session is successfully admitted. The later switch trigger still applies
-- ordinary live admission capacity, restrictions and cooldown.
CREATE FUNCTION game_channel_placement_admit() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE placement record;
BEGIN
    SELECT p.operation_id,t.world_id,t.channel_id INTO placement
    FROM public.game_character_pending_channel_placements p
    JOIN public.game_character_channel_transfers t USING(operation_id)
    WHERE p.character_id=NEW.character_id FOR UPDATE OF p;
    IF FOUND THEN
        IF (NEW.world_id,NEW.channel_id) IS DISTINCT FROM (placement.world_id,placement.channel_id) THEN
            RAISE EXCEPTION 'Admit through the committed Channel' USING ERRCODE='OTH02', DETAIL='TRANSITION';
        END IF;
        DELETE FROM public.game_character_pending_channel_placements WHERE operation_id=placement.operation_id;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_channel_placement_admit() FROM PUBLIC;
CREATE TRIGGER game_channel_placement_admit AFTER INSERT ON game_durability_fresh_admission_receipts
    FOR EACH ROW EXECUTE FUNCTION game_channel_placement_admit();

-- Same revision and offline predicates as the existing Character owner.
DO $migration$
DECLARE body text;
BEGIN
    SELECT pg_get_functiondef('game_character_root_revision_guard()'::regprocedure) INTO STRICT body;
    EXECUTE regexp_replace(body, E'\\mBEGIN\\M', $branch$BEGIN
    IF TG_OP='UPDATE'
       AND (to_jsonb(NEW)-ARRAY['character_revision','name_key']) =
           (to_jsonb(OLD)-ARRAY['character_revision','name_key'])
       AND EXISTS (
           SELECT FROM game_character_channel_transfers c
           WHERE c.character_id=OLD.character_id AND c.world_id=OLD.world_id
             AND c.old_revision=OLD.character_revision AND c.new_revision=NEW.character_revision
             AND c.created_xact_id=pg_current_xact_id()
       )
       AND NOT EXISTS (SELECT FROM game_durability_reconnect_sessions s
                       WHERE s.character_id=OLD.character_id AND s.session_state IN (1,2))
       AND NOT EXISTS (SELECT FROM game_durability_admission_character_guards c
                       WHERE c.character_id=OLD.character_id AND c.holder_game_session_id IS NOT NULL)
       AND NOT EXISTS (SELECT FROM game_durability_admission_account_guards a
                       WHERE a.account_id=OLD.account_id AND a.presence_character_id=OLD.character_id)
    THEN RETURN NEW; END IF;$branch$);

    SELECT pg_get_functiondef('game_character_progression_state_guard()'::regprocedure) INTO STRICT body;
    EXECUTE regexp_replace(body, E'\\mBEGIN\\M', $branch$BEGIN
    IF TG_OP='UPDATE'
       AND (to_jsonb(NEW)-'character_revision')=(to_jsonb(OLD)-'character_revision')
       AND EXISTS (
           SELECT FROM game_character_channel_transfers c
           WHERE c.character_id=OLD.character_id AND c.old_revision=OLD.character_revision
             AND c.new_revision=NEW.character_revision AND c.created_xact_id=pg_current_xact_id()
       )
    THEN RETURN NEW; END IF;$branch$);

    SELECT pg_get_functiondef('game_character_service_projection_trigger()'::regprocedure) INTO STRICT body;
    IF position('SELECT 1 FROM game_character_world_transfers WHERE character_id=NEW.character_id' IN body)=0 THEN
        RAISE EXCEPTION 'character service projection capture anchor missing';
    END IF;
    EXECUTE replace(body,
        'SELECT 1 FROM game_character_world_transfers WHERE character_id=NEW.character_id AND created_xact_id=pg_current_xact_id()',
        $capture$SELECT 1 FROM game_character_world_transfers WHERE character_id=NEW.character_id AND created_xact_id=pg_current_xact_id()
            UNION ALL
            SELECT 1 FROM game_character_channel_transfers WHERE character_id=NEW.character_id AND created_xact_id=pg_current_xact_id()$capture$);

    SELECT pg_get_functiondef('game_character_world_transfer_proven()'::regprocedure) INTO STRICT body;
    EXECUTE regexp_replace(body, E'\\mBEGIN\\M', $branch$BEGIN
    IF NEW.admin_placement THEN RETURN NULL; END IF;$branch$);
END
$migration$;

CREATE OR REPLACE VIEW game_character_service_revision_chain WITH(security_invoker=true) AS
    SELECT character_id,old_revision AS original_character_revision,new_revision AS committed_character_revision,
           level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,
           content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision
    FROM game_character_service_changes
    UNION ALL
    SELECT character_id,old_revision,new_revision,level_before,level_after,experience_before,experience_after,
           profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,
           declaration_revision,policy_revision,reward_revision
    FROM game_character_world_transfers
    UNION ALL
    SELECT character_id,old_revision,new_revision,level_before,level_after,experience_before,experience_after,
           profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,
           declaration_revision,policy_revision,reward_revision
    FROM game_character_channel_transfers;

-- A transition cannot graft a new revision onto an old placement receipt.
CREATE FUNCTION game_character_placement_transition_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF TG_TABLE_NAME='game_character_world_transfers' THEN
        IF NOT NEW.admin_placement THEN RETURN NULL; END IF;
    END IF;
    IF NOT EXISTS (
        SELECT FROM public.game_character_placement_commits c
        WHERE c.operation_id=NEW.operation_id AND c.created_xact_id=NEW.created_xact_id
    ) THEN
        RAISE EXCEPTION 'Placement transition requires a receipt from this transaction';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_character_placement_transition_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_character_placement_world_proven AFTER INSERT ON game_character_world_transfers
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_character_placement_transition_proven();
CREATE CONSTRAINT TRIGGER game_character_placement_channel_proven AFTER INSERT ON game_character_channel_transfers
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_character_placement_transition_proven();

CREATE FUNCTION game_character_placement_commit_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    permit public.game_character_placement_reservations;
    result jsonb;
    envelope jsonb;
BEGIN
    SELECT * INTO STRICT permit FROM public.game_character_placement_reservations
    WHERE reservation_ref=NEW.reservation_ref;
    IF clock_timestamp()>=permit.expires_at THEN
        RAISE EXCEPTION 'Placement permit expired' USING ERRCODE='AD001';
    END IF;
    SELECT n.receipt #> '{result,result}',t.envelope INTO result,envelope
    FROM public.admin_node_receipts n
    JOIN public.admin_effect_authorization_audit a USING(request_id,operation_id)
    JOIN public.admin_effect_commands c ON c.operation_id=n.operation_id
    JOIN public.admin_effect_attempts t ON t.request_id=n.request_id AND t.state='committed'
    WHERE n.operation_id=NEW.operation_id AND n.xmin=pg_current_xact_id()::xid
      AND a.approver IS NOT NULL AND c.intent_digest=public.game_character_placement_command_digest(
          permit.intent_digest,t.envelope #>> '{params,preview_digest}')
      AND n.receipt->'preview'='null'::jsonb
      AND n.receipt #>> '{result,operation}'='character.transfer.placement';
    IF clock_timestamp() >= (envelope #>> '{actor,step_up_at}')::timestamptz + interval '5 minutes'
        OR clock_timestamp() >= (envelope #>> '{approvals,0,approved_at}')::timestamptz + interval '30 minutes'
    THEN
        RAISE EXCEPTION 'Placement staff authority expired' USING ERRCODE='AD001';
    END IF;
    IF permit.operation_id<>NEW.operation_id OR result IS NULL OR NOT result @> jsonb_build_object(
        'character_id',permit.character_id, 'account_id',permit.account_id,
        'character_revision',NEW.new_revision::text, 'recovery_generation',permit.recovery_generation::text
    ) OR NOT EXISTS (
        SELECT FROM public.game_character_roots
        WHERE character_id=permit.character_id AND account_id=permit.account_id
          AND world_id=permit.world_id AND lifecycle=1 AND character_revision=NEW.new_revision
    ) THEN
        RAISE EXCEPTION 'Placement requires its exact authorized receipt and root';
    END IF;
    IF permit.channel_id IS NULL THEN
        IF NOT result->'placement' @> jsonb_build_object('command','TransferCharacterWorld',
            'from_world_id',permit.from_world_id,'world_id',permit.world_id)
            OR NOT EXISTS (
                SELECT FROM public.game_character_world_transfers t
                WHERE t.operation_id=NEW.operation_id AND t.admin_placement
                  AND t.character_id=permit.character_id AND t.old_revision=NEW.old_revision
                  AND t.new_revision=NEW.new_revision AND t.from_world_id=permit.from_world_id
                  AND t.to_world_id=permit.world_id AND t.created_xact_id=NEW.created_xact_id
            ) THEN RAISE EXCEPTION 'Placement requires the exact World transition'; END IF;
    ELSE
        IF NOT result->'placement' @> jsonb_build_object('command','TransferCharacterChannel',
            'world_id',permit.world_id,'from_channel_id',permit.from_channel_id,'channel_id',permit.channel_id)
            OR NOT EXISTS (
                SELECT FROM public.game_character_channel_transfers t
                JOIN public.game_character_pending_channel_placements p USING(operation_id,character_id)
                WHERE t.operation_id=NEW.operation_id AND t.character_id=permit.character_id
                  AND t.old_revision=NEW.old_revision AND t.new_revision=NEW.new_revision
                  AND t.world_id=permit.world_id AND t.from_channel_id=permit.from_channel_id
                  AND t.channel_id=permit.channel_id AND t.created_xact_id=NEW.created_xact_id
            ) THEN RAISE EXCEPTION 'Placement requires the exact Channel transition'; END IF;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_character_placement_commit_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_character_placement_commit_proven AFTER INSERT ON game_character_placement_commits
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_character_placement_commit_proven();

CREATE FUNCTION game_character_placement_settlement(
    p_request jsonb,p_issuer text,p_intent text,p_command text,p_agent text,p_epoch bigint,p_generation numeric
) RETURNS jsonb LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    operation uuid := (p_request->>'admin_operation_id')::uuid;
    delivery uuid := (p_request->>'request_id')::uuid;
    route_key text := 'world/' || (p_request #>> '{target,world_id}');
    expires timestamptz := (p_request->>'expires_at')::timestamptz;
    restored public.game_character_recovery_admissions;
    original public.admin_effect_commands;
    attempt public.admin_effect_attempts;
    stop public.game_character_placement_recovery_stops;
    ledger jsonb;
    retained jsonb;
    state text;
BEGIN
    IF p_request->>'operation' IS DISTINCT FROM 'character.transfer.placement'
        OR p_request->'operation_version' IS DISTINCT FROM '1'::jsonb
        OR p_request->'dry_run' IS DISTINCT FROM 'false'::jsonb
        OR p_request #>> '{params,transfer_operation_id}' IS DISTINCT FROM operation::text
        OR p_command IS NULL OR p_command IS DISTINCT FROM public.game_character_placement_command_digest(
            p_intent,p_request #>> '{params,preview_digest}') OR expires IS NULL
        OR NOT EXISTS (SELECT FROM public.admin_effect_authority a
                       WHERE a.singleton AND 'platform/' || a.environment=p_issuer FOR SHARE)
        OR NOT EXISTS (SELECT FROM public.admin_effect_owners o
                       WHERE o.route=route_key AND o.agent_id=p_agent AND o.owner_epoch=p_epoch FOR SHARE)
    THEN RETURN NULL; END IF;

    SELECT * INTO original FROM public.admin_effect_commands c WHERE c.operation_id=operation FOR UPDATE;
    IF FOUND AND (original.issuer,original.route,original.intent_digest) IS DISTINCT FROM (p_issuer,route_key,p_command)
    THEN RETURN NULL; END IF;
    SELECT * INTO attempt FROM public.admin_effect_attempts a WHERE a.request_id=delivery FOR UPDATE;
    IF FOUND AND (attempt.operation_id IS DISTINCT FROM operation OR attempt.envelope IS DISTINCT FROM p_request)
    THEN RETURN NULL; END IF;

    PERFORM pg_advisory_xact_lock_shared(hashtextextended('oteryn:character-recovery-admission',0));
    SELECT * INTO restored FROM public.game_character_recovery_admissions
    ORDER BY recovery_generation DESC LIMIT 1 FOR SHARE;
    IF NOT FOUND OR restored.recovery_generation IS DISTINCT FROM p_generation THEN RETURN NULL; END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:character-operation:'||replace(operation::text,'-',''),0));

    IF attempt.request_id IS NOT NULL THEN
        ledger := public.game_admin_reconcile_effect_ledger(p_issuer,operation,p_command,delivery,p_agent,p_epoch,NULL);
        state := ledger->>'status';
        retained := ledger->'receipt';
    END IF;

    IF state='committed' THEN
        IF NOT EXISTS (
            SELECT FROM public.game_character_placement_commits c
            JOIN public.game_character_placement_reservations r USING(reservation_ref)
            JOIN public.admin_node_receipts n ON n.operation_id=c.operation_id AND n.request_id=delivery
            WHERE c.operation_id=operation AND r.operation_id=operation AND r.intent_digest=p_intent
              AND n.receipt=retained AND n.receipt->'preview'='null'::jsonb
              AND n.receipt #>> '{result,operation}'='character.transfer.placement'
              AND (n.receipt #>> '{result,result,recovery_generation}')::numeric=r.recovery_generation
              AND r.recovery_generation<=p_generation
              AND (EXISTS (SELECT FROM public.game_character_world_transfers w
                           WHERE w.operation_id=operation AND w.admin_placement AND w.new_revision=c.new_revision)
                   OR EXISTS (SELECT FROM public.game_character_channel_transfers t
                              WHERE t.operation_id=operation AND t.new_revision=c.new_revision))
        ) THEN RETURN NULL; END IF;
    ELSE
        -- A contradictory receipt or transition is never absence evidence.
        IF EXISTS (SELECT FROM public.admin_node_receipts n WHERE n.operation_id=operation OR n.request_id=delivery)
            OR EXISTS (SELECT FROM public.game_character_service_receipts d WHERE d.operation_id=operation)
            OR EXISTS (SELECT FROM public.game_character_placement_commits c WHERE c.operation_id=operation)
            OR EXISTS (SELECT FROM public.game_character_world_transfers w WHERE w.operation_id=operation)
            OR EXISTS (SELECT FROM public.game_character_channel_transfers t WHERE t.operation_id=operation)
            OR EXISTS (SELECT FROM public.admin_effect_attempts a WHERE a.operation_id=operation
                       AND a.request_id<>delivery AND a.state IN ('pending','committed'))
        THEN RETURN NULL; END IF;
        IF state='issued_unknown' AND clock_timestamp()>=expires THEN
            ledger := public.game_admin_reconcile_effect_ledger(
                p_issuer,operation,p_command,delivery,p_agent,p_epoch,'ADM_EXPIRED');
            state := ledger->>'status';
            retained := ledger->'receipt';
        END IF;
        IF state IS DISTINCT FROM 'no_effect' THEN
            IF restored.recovery_generation<=1 OR extract(epoch FROM expires)>restored.issued_at
                OR clock_timestamp()<expires OR attempt.request_id IS NOT NULL
            THEN RETURN NULL; END IF;
            INSERT INTO public.game_character_placement_recovery_stops
                (operation_id,request_id,issuer,intent_digest,closed_at,ledger_id,recovery_generation)
            VALUES(operation,delivery,p_issuer,p_intent,clock_timestamp(),gen_random_uuid(),p_generation)
            ON CONFLICT DO NOTHING;
            SELECT * INTO stop FROM public.game_character_placement_recovery_stops s
            WHERE s.operation_id=operation AND s.request_id=delivery AND s.issuer=p_issuer AND s.intent_digest=p_intent;
            IF NOT FOUND THEN RETURN NULL; END IF;
            state := 'no_effect';
            retained := jsonb_build_object('ledger_id',stop.ledger_id,'closed_at',stop.closed_at,'reason','ADM_EXPIRED');
        END IF;
    END IF;
    RETURN jsonb_build_object(
        'contract','oteryn.character-placement-settlement.v1', 'issuer',p_issuer,
        'admin_operation_id',operation, 'request_id',delivery, 'intent_digest',p_intent,
        'current_agent_id',p_agent, 'current_owner_epoch',p_epoch,
        'recovery_generation',restored.recovery_generation::text,'recovery_event_id',restored.recovery_event_id,
        'outcome',jsonb_build_object('status',state,'receipt',retained));
END $$;
REVOKE ALL ON FUNCTION game_character_placement_settlement(jsonb,text,text,text,text,bigint,numeric) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_character_placement_settlement(jsonb,text,text,text,text,bigint,numeric) TO oteryn_game_control;
