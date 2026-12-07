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

CREATE FUNCTION game_character_placement_commit_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    permit public.game_character_placement_reservations;
    result jsonb;
BEGIN
    SELECT * INTO STRICT permit FROM public.game_character_placement_reservations
    WHERE reservation_ref=NEW.reservation_ref;
    IF clock_timestamp()>=permit.expires_at THEN
        RAISE EXCEPTION 'Placement permit expired' USING ERRCODE='AD001';
    END IF;
    SELECT n.receipt #> '{result,result}' INTO result
    FROM public.admin_node_receipts n
    JOIN public.admin_effect_authorization_audit a USING(request_id,operation_id)
    JOIN public.admin_effect_commands c ON c.operation_id=n.operation_id
    WHERE n.operation_id=NEW.operation_id AND n.xmin=pg_current_xact_id()::xid
      AND a.approver IS NOT NULL AND c.intent_digest=permit.intent_digest
      AND n.receipt->'preview'='null'::jsonb
      AND n.receipt #>> '{result,operation}'='character.transfer.placement';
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
