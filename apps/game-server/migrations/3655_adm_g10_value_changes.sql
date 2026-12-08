-- ADM-G10 native roster enrollment and pending grant evidence. A pending row
-- cannot activate native signing rights. The verified roster reload owns that
-- transition. Runtime writes require the ADM effect authorization integration.
CREATE TABLE game_adm_g10_staff_enrollment (
    environment text NOT NULL CHECK (environment ~ '^[A-Za-z0-9_.@-]{1,64}$'),
    principal text NOT NULL CHECK (principal ~ '^[A-Za-z0-9_.@-]{1,64}$'),
    key_fingerprint text NOT NULL CHECK (key_fingerprint ~ '^SHA256:[A-Za-z0-9+/]{43}$'),
    account_id uuid NOT NULL,
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    revision bigint NOT NULL CHECK (revision > 0),
    enabled boolean NOT NULL DEFAULT false,
    PRIMARY KEY (environment, principal),
    UNIQUE (environment, key_fingerprint)
);
CREATE INDEX game_adm_g10_staff_enrollment_character ON game_adm_g10_staff_enrollment(character_id);

CREATE TABLE game_adm_g10_pending_gm_grants (
    environment text NOT NULL,
    issuer text NOT NULL CHECK (length(issuer) BETWEEN 1 AND 128),
    operation_id uuid NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    principal text NOT NULL,
    account_id uuid NOT NULL,
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    key_fingerprint text NOT NULL CHECK (key_fingerprint ~ '^SHA256:[A-Za-z0-9+/]{43}$'),
    enrollment_revision bigint NOT NULL CHECK (enrollment_revision > 0),
    expected_roster_revision text NOT NULL CHECK (expected_roster_revision ~ '^[a-f0-9]{64}$'),
    grant_revision bigint NOT NULL CHECK (grant_revision > 0),
    granted_at bigint NOT NULL CHECK (granted_at > 0),
    expires_at bigint NOT NULL CHECK (expires_at > granted_at),
    PRIMARY KEY (environment, issuer, operation_id),
    UNIQUE (environment, principal, grant_revision)
);
CREATE INDEX game_adm_g10_pending_gm_grants_character
    ON game_adm_g10_pending_gm_grants(character_id, environment, expires_at);

-- The restricted effect evidence is append-only. Its source and causation are
-- stable independently of whether an ADM result can be published yet.
CREATE TABLE game_adm_g10_admin_outbox (
    event_id uuid PRIMARY KEY DEFAULT game_character_uuid_v7(),
    environment text NOT NULL,
    issuer text NOT NULL,
    operation_id uuid NOT NULL,
    operation text NOT NULL CHECK (operation IN ('player.gm.grant', 'player.stats.set')),
    event_family text NOT NULL DEFAULT 'ADMIN_ACTION' CHECK (event_family = 'ADMIN_ACTION'),
    source text NOT NULL DEFAULT 'ADMIN' CHECK (source = 'ADMIN'),
    reason_ref text NOT NULL CHECK (length(reason_ref) BETWEEN 1 AND 128),
    occurred_at bigint NOT NULL CHECK (occurred_at > 0),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE (environment, issuer, operation_id)
);

REVOKE ALL ON game_adm_g10_staff_enrollment, game_adm_g10_pending_gm_grants,
    game_adm_g10_admin_outbox FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_adm_g10_staff_enrollment TO oteryn_game_control;
GRANT SELECT ON game_adm_g10_pending_gm_grants, game_adm_g10_admin_outbox TO oteryn_game_control;

CREATE TRIGGER game_adm_g10_pending_gm_grants_immutable BEFORE UPDATE OR DELETE
    ON game_adm_g10_pending_gm_grants FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_adm_g10_admin_outbox_immutable BEFORE UPDATE OR DELETE
    ON game_adm_g10_admin_outbox FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_adm_g10_pending_gm_grants_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_pending_gm_grants EXECUTE FUNCTION game_character_reject_truncate();
CREATE TRIGGER game_adm_g10_admin_outbox_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_admin_outbox EXECUTE FUNCTION game_character_reject_truncate();

CREATE FUNCTION game_adm_g10_gm_grant_has_event() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF clock_timestamp() >= to_timestamp(NEW.expires_at) THEN
        RAISE EXCEPTION USING ERRCODE='AD001', MESSAGE='ADM GM grant expiry elapsed';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM game_adm_g10_admin_outbox o
        WHERE o.operation = 'player.gm.grant'
          AND o.created_xact_id=pg_current_xact_id()
          AND (o.environment, o.issuer, o.operation_id, o.occurred_at) =
              (NEW.environment, NEW.issuer, NEW.operation_id, NEW.granted_at)
    ) THEN
        RAISE EXCEPTION 'pending GM grant requires an ADMIN outbox event' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_adm_g10_gm_grant_has_event() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_adm_g10_gm_grant_has_event
    AFTER INSERT ON game_adm_g10_pending_gm_grants DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_adm_g10_gm_grant_has_event();

-- The admin cause participates in both native build and progression chains.
-- Extend the current direction predicate while preserving all native cases.
DO $$
DECLARE direction text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT direction FROM pg_constraint
    WHERE conrelid='game_character_build_receipts'::regclass
      AND conname='game_character_build_receipts_cause_direction';
    ALTER TABLE game_character_build_receipts DROP CONSTRAINT game_character_build_receipts_cause_direction;
    EXECUTE format('ALTER TABLE game_character_build_receipts ADD CONSTRAINT
        game_character_build_receipts_cause_direction CHECK (
            CASE WHEN cause = ''admin_correction''
            THEN vocation_after = vocation_before
              AND (offline_pool_s_after,offline_skill_after) = (offline_pool_s_before,offline_skill_before)
            ELSE (%s) END)', direction);
END;
$$;
ALTER TABLE game_character_build_receipts
    DROP CONSTRAINT game_character_build_receipts_cause_check,
    ADD CONSTRAINT game_character_build_receipts_cause_check
        CHECK (cause IN ('training','resting_stamina','vocation_choice','vocation_trial',
                         'promotion','logout','offline_settlement','admin_correction')),
    DROP CONSTRAINT game_character_build_receipts_check1,
    ADD CONSTRAINT game_character_build_receipts_level_after_check
        CHECK (level_after BETWEEN 1 AND 4294967295
               AND (cause='admin_correction' OR level_after=level_before)),
    DROP CONSTRAINT game_character_build_receipts_check2,
    ADD CONSTRAINT game_character_build_receipts_experience_after_check
        CHECK (experience_after >= 0
               AND (cause='admin_correction' OR experience_after=experience_before));

DO $$
DECLARE
    body text;
    native_causes text := $needle$b.cause NOT IN ('training','resting_stamina','logout','offline_settlement')$needle$;
BEGIN
    SELECT pg_get_functiondef('game_verify_training_integrity(uuid)'::regprocedure) INTO STRICT body;
    IF position(native_causes IN body)=0 THEN
        RAISE EXCEPTION 'expected native stamina provenance arm';
    END IF;
    EXECUTE replace(body, native_causes,
        'b.cause NOT IN (''training'',''resting_stamina'',''logout'',''offline_settlement'',''admin_correction'')');
END;
$$;

CREATE TABLE game_adm_g10_stats_receipts (
    environment text NOT NULL CHECK (environment ~ '^[A-Za-z0-9_.@-]{1,64}$'),
    issuer text NOT NULL CHECK (length(issuer) BETWEEN 1 AND 128),
    operation_id uuid NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    build_occurrence_id uuid NOT NULL UNIQUE REFERENCES game_character_build_receipts(build_occurrence_id),
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id),
    before_state jsonb NOT NULL CHECK (jsonb_typeof(before_state)='object'),
    after_state jsonb NOT NULL CHECK (jsonb_typeof(after_state)='object'),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    PRIMARY KEY (environment, issuer, operation_id)
);
CREATE INDEX game_adm_g10_stats_receipts_character ON game_adm_g10_stats_receipts(character_id, created_xact_id);
CREATE TABLE game_adm_g10_capacity (
    character_id uuid PRIMARY KEY REFERENCES game_character_roots(character_id),
    capacity_centi_ounces bigint NOT NULL CHECK (capacity_centi_ounces BETWEEN 0 AND 4294967295),
    build_occurrence_id uuid NOT NULL UNIQUE REFERENCES game_adm_g10_stats_receipts(build_occurrence_id)
);

REVOKE ALL ON game_adm_g10_stats_receipts, game_adm_g10_capacity FROM PUBLIC;
GRANT SELECT ON game_adm_g10_stats_receipts, game_adm_g10_capacity TO oteryn_game_control;
GRANT SELECT ON game_adm_g10_capacity TO oteryn_game_runtime;
CREATE TRIGGER game_adm_g10_stats_receipts_immutable BEFORE UPDATE OR DELETE
    ON game_adm_g10_stats_receipts FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_adm_g10_stats_receipts_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_stats_receipts EXECUTE FUNCTION game_character_reject_truncate();
CREATE TRIGGER game_adm_g10_capacity_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_capacity EXECUTE FUNCTION game_character_reject_truncate();

CREATE FUNCTION game_adm_g10_admin_build_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_adm_g10_stats_receipts r JOIN game_adm_g10_admin_outbox o
          ON (r.environment,r.issuer,r.operation_id)=(o.environment,o.issuer,o.operation_id)
        WHERE r.build_occurrence_id=NEW.build_occurrence_id
          AND r.character_id=NEW.character_id AND r.created_xact_id=pg_current_xact_id()
          AND o.created_xact_id=pg_current_xact_id()
          AND o.operation='player.stats.set'
    ) THEN
        RAISE EXCEPTION 'administrative correction requires receipt and ADMIN outbox event' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER game_adm_g10_admin_build_proof AFTER INSERT ON game_character_build_receipts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.cause='admin_correction')
    EXECUTE FUNCTION game_adm_g10_admin_build_proof();
REVOKE ALL ON FUNCTION game_adm_g10_admin_build_proof() FROM PUBLIC;

CREATE FUNCTION game_adm_g10_admin_event_proof() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.operation='player.gm.grant' AND NOT EXISTS(
            SELECT 1 FROM game_adm_g10_pending_gm_grants g
            WHERE (g.environment,g.issuer,g.operation_id,g.granted_at)=
                  (NEW.environment,NEW.issuer,NEW.operation_id,NEW.occurred_at)))
       OR (NEW.operation='player.stats.set' AND NOT EXISTS(
            SELECT 1 FROM game_adm_g10_stats_receipts r
            JOIN game_character_build_receipts b USING(build_occurrence_id)
            WHERE (r.environment,r.issuer,r.operation_id)=(NEW.environment,NEW.issuer,NEW.operation_id)
              AND r.created_xact_id=pg_current_xact_id() AND b.created_xact_id=pg_current_xact_id()
              AND b.character_id=r.character_id AND b.cause='admin_correction')) THEN
        RAISE EXCEPTION 'ADMIN outbox event requires the bound native effect' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
CREATE CONSTRAINT TRIGGER game_adm_g10_admin_event_proof AFTER INSERT ON game_adm_g10_admin_outbox
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_adm_g10_admin_event_proof();
REVOKE ALL ON FUNCTION game_adm_g10_admin_event_proof() FROM PUBLIC;

CREATE OR REPLACE FUNCTION game_character_blessing_consumption_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM game_character_death_receipts d
                    WHERE d.character_id = OLD.character_id
                      AND d.created_xact_id = pg_current_xact_id()
                      AND OLD.blessing_key = ANY (d.blessings_before)
                      AND NOT (OLD.blessing_key = ANY (d.blessings_after)))
       AND NOT EXISTS (
            SELECT 1 FROM game_adm_g10_stats_receipts r
            WHERE r.character_id=OLD.character_id AND r.created_xact_id=pg_current_xact_id()
              AND (r.before_state->'blessings') ? OLD.blessing_key
              AND NOT ((r.after_state->'blessings') ? OLD.blessing_key)
       ) THEN
        RAISE EXCEPTION 'blessing removal requires same-transaction death or administrative correction'
            USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;

DO $$
BEGIN
    EXECUTE format('ALTER FUNCTION game_adm_g10_admin_build_proof() SET search_path=pg_catalog,%I,pg_temp',current_schema());
    EXECUTE format('ALTER FUNCTION game_character_blessing_consumption_guard() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END;
$$;

-- A managed principal keeps its ADM scope across verified native roster
-- reloads. Direct roster edits cannot exercise an expired/pending ADM grant.
CREATE FUNCTION game_adm_g10_native_principal_allowed(
    p_environment text, p_principal text, p_character uuid, p_activation text, p_roster text
) RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE
    enrollment game_adm_g10_staff_enrollment%ROWTYPE;
BEGIN
    IF current_setting('transaction_read_only')='off' THEN
        PERFORM 1 FROM game_staff_control_heads
        WHERE environment=p_environment AND activation_sha256=p_activation FOR SHARE;
        IF NOT FOUND THEN RETURN false; END IF;
    END IF;
    SELECT * INTO enrollment FROM game_adm_g10_staff_enrollment
    WHERE environment=p_environment AND principal=p_principal;
    IF NOT FOUND THEN
        RETURN true;
    END IF;
    IF NOT enrollment.enabled OR enrollment.character_id<>p_character THEN
        RETURN false;
    END IF;
    RETURN EXISTS(
        SELECT 1 FROM game_adm_g10_pending_gm_grants g
        JOIN game_character_roots c ON c.character_id=g.character_id
        JOIN game_staff_rosters r ON r.environment=g.environment AND r.principal=g.principal
        JOIN game_staff_control_heads h ON h.environment=r.environment
            AND h.activation_sha256=r.activation_sha256
        WHERE g.environment=p_environment AND g.principal=p_principal
          AND g.account_id=enrollment.account_id AND g.character_id=enrollment.character_id
          AND g.world_id=enrollment.world_id AND g.enrollment_revision=enrollment.revision
          AND g.key_fingerprint=enrollment.key_fingerprint
          AND c.account_id=g.account_id AND c.world_id=g.world_id AND c.lifecycle=1
          AND r.activation_sha256=p_activation AND r.roster_sha256=p_roster AND r.role='GM'
          AND r.key_fingerprint=g.key_fingerprint
          AND r.roster_sha256<>g.expected_roster_revision
          AND g.expires_at>floor(extract(epoch FROM clock_timestamp()))::bigint
    );
END;
$$;

CREATE FUNCTION game_adm_g10_enrollment_order() RETURNS trigger LANGUAGE plpgsql
SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    PERFORM 1 FROM game_staff_control_heads WHERE environment=NEW.environment FOR UPDATE;
    IF NOT FOUND OR (TG_OP='UPDATE' AND
        (NEW.environment<>OLD.environment OR NEW.principal<>OLD.principal OR NEW.revision<>OLD.revision+1)) THEN
        RAISE EXCEPTION 'staff enrollment requires a roster head and monotone revision'
            USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER game_adm_g10_enrollment_order BEFORE INSERT OR UPDATE
    ON game_adm_g10_staff_enrollment FOR EACH ROW EXECUTE FUNCTION game_adm_g10_enrollment_order();
CREATE TRIGGER game_adm_g10_staff_enrollment_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_staff_enrollment EXECUTE FUNCTION game_character_reject_truncate();

DO $$
BEGIN
    EXECUTE format('ALTER FUNCTION game_adm_g10_native_principal_allowed(text,text,uuid,text,text) SET search_path=pg_catalog,%I,pg_temp',current_schema());
    EXECUTE format('ALTER FUNCTION game_adm_g10_enrollment_order() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END;
$$;
REVOKE ALL ON FUNCTION game_adm_g10_native_principal_allowed(text,text,uuid,text,text),
    game_adm_g10_enrollment_order() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_adm_g10_native_principal_allowed(text,text,uuid,text,text)
    TO oteryn_game_runtime;

-- Lock acquisition and authority checking are owned by GPO-0. The node uses
-- the environment already fixed by the registered command, never request data.
CREATE FUNCTION game_adm_g10_environment() RETURNS text LANGUAGE sql SECURITY DEFINER
SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT environment FROM public.admin_effect_authority WHERE singleton AND revision>0
$$;
REVOKE ALL ON FUNCTION game_adm_g10_environment() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_adm_g10_environment() TO oteryn_game_runtime;

-- Prove that the write transaction owns the GPO-0 authorization recorded for
-- the exact registered execution. A retained audit from an earlier
-- transaction never qualifies a fresh write.
CREATE FUNCTION game_adm_g10_has_authorization(
    p_environment text, p_operation_id uuid, p_operation text, p_character uuid
) RETURNS boolean LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
    SELECT EXISTS (
        SELECT 1 FROM admin_effect_authorization_audit d
        JOIN admin_effect_attempts a USING(request_id,operation_id)
        JOIN admin_effect_commands cmd USING(operation_id)
        JOIN game_character_roots c ON c.character_id=p_character
        WHERE d.operation_id=p_operation_id AND cmd.issuer='platform/' || p_environment
          AND a.envelope->>'operation'=p_operation AND a.envelope->>'dry_run'='false'
          AND a.envelope #>> '{target,character_id}'=c.character_id::text
          AND a.envelope #>> '{target,world_id}'=c.world_id::text
          AND a.envelope #>> '{target,account_ref}'=c.account_id::text
          AND d.checked_xact=pg_current_xact_id()
          AND clock_timestamp()<d.expires_at
    )
$$;

-- The private stats projection can insert only blessings added by a current
-- administrative correction. Preserve native purchase provenance.
CREATE OR REPLACE FUNCTION game_character_blessing_purchase_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_character_npc_purchase_receipts r
        WHERE r.character_id=NEW.character_id
          AND NEW.blessing_key=ANY(COALESCE(r.blessing_keys,ARRAY[r.blessing_key]))
          AND r.purchase_occurrence_id::text=NEW.provenance AND r.cause_kind=3
          AND r.created_xact_id=pg_current_xact_id()
    ) AND NOT EXISTS (
        SELECT 1 FROM game_adm_g10_stats_receipts r
        WHERE r.character_id=NEW.character_id
          AND NEW.provenance='ADMIN:' || r.operation_id::text
          AND r.created_xact_id=pg_current_xact_id()
          AND NOT ((r.before_state->'blessings') ? NEW.blessing_key)
          AND (r.after_state->'blessings') ? NEW.blessing_key
          AND game_adm_g10_has_authorization(r.environment,r.operation_id,'player.stats.set',r.character_id)
    ) THEN
        RAISE EXCEPTION 'blessing requires a same-transaction purchase or administrative correction'
            USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;

CREATE FUNCTION game_adm_g10_authorized_stage() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT game_adm_g10_has_authorization(
        NEW.environment,NEW.operation_id,TG_ARGV[0],NEW.character_id
    ) THEN
        RAISE EXCEPTION 'ADM-G10 stage requires current effect authorization' USING ERRCODE='42501';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER game_adm_g10_grant_authorized BEFORE INSERT ON game_adm_g10_pending_gm_grants
    FOR EACH ROW EXECUTE FUNCTION game_adm_g10_authorized_stage('player.gm.grant');
CREATE TRIGGER game_adm_g10_stats_authorized BEFORE INSERT ON game_adm_g10_stats_receipts
    FOR EACH ROW EXECUTE FUNCTION game_adm_g10_authorized_stage('player.stats.set');

CREATE FUNCTION game_adm_g10_project_stamina_and_blessings(p_occurrence uuid) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE correction game_adm_g10_stats_receipts%ROWTYPE;
BEGIN
    SELECT * INTO STRICT correction FROM game_adm_g10_stats_receipts
    WHERE build_occurrence_id=p_occurrence AND created_xact_id=pg_current_xact_id();
    IF NOT game_adm_g10_has_authorization(
        correction.environment,correction.operation_id,'player.stats.set',correction.character_id
    ) THEN
        RAISE EXCEPTION 'stats projection requires current effect authorization' USING ERRCODE='42501';
    END IF;
    UPDATE game_character_build_state s SET stamina_minutes=b.stamina_minutes_after
    FROM game_character_build_receipts b
    WHERE s.last_build_occurrence_id=p_occurrence AND b.build_occurrence_id=p_occurrence
      AND b.cause='admin_correction' AND b.character_id=correction.character_id
      AND b.character_id=s.character_id AND s.committed_character_revision=b.committed_character_revision;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'admin stats require the exact native build successor' USING ERRCODE='23514';
    END IF;
    IF correction.before_state->'blessings' IS DISTINCT FROM correction.after_state->'blessings' THEN
        DELETE FROM game_character_blessings b
        WHERE b.character_id=correction.character_id
          AND NOT ((correction.after_state->'blessings') ? b.blessing_key);
        INSERT INTO game_character_blessings(character_id,blessing_key,provenance)
        SELECT correction.character_id,key,'ADMIN:' || correction.operation_id::text
        FROM jsonb_array_elements_text(correction.after_state->'blessings') key
        ON CONFLICT (character_id,blessing_key) DO NOTHING;
    END IF;
END;
$$;

CREATE FUNCTION game_adm_g10_capacity_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_adm_g10_stats_receipts r
        WHERE r.build_occurrence_id=NEW.build_occurrence_id AND r.character_id=NEW.character_id
          AND r.created_xact_id=pg_current_xact_id()
          AND (r.after_state->>'capacity_override')::bigint=NEW.capacity_centi_ounces
          AND game_adm_g10_has_authorization(r.environment,r.operation_id,'player.stats.set',r.character_id)
    ) THEN
        RAISE EXCEPTION 'capacity override requires a same-transaction stats correction' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER game_adm_g10_capacity_proof BEFORE INSERT OR UPDATE ON game_adm_g10_capacity
    FOR EACH ROW EXECUTE FUNCTION game_adm_g10_capacity_proof();

DO $$
DECLARE signature text;
BEGIN
    FOREACH signature IN ARRAY ARRAY[
        'game_adm_g10_has_authorization(text,uuid,text,uuid)',
        'game_character_blessing_purchase_guard()',
        'game_adm_g10_authorized_stage()',
        'game_adm_g10_project_stamina_and_blessings(uuid)',
        'game_adm_g10_capacity_proof()',
        'game_adm_g10_environment()'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
    END LOOP;
END;
$$;
REVOKE ALL ON FUNCTION game_adm_g10_has_authorization(text,uuid,text,uuid),
    game_adm_g10_authorized_stage(), game_adm_g10_project_stamina_and_blessings(uuid),
    game_adm_g10_capacity_proof() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_adm_g10_project_stamina_and_blessings(uuid) TO oteryn_game_runtime;
GRANT SELECT ON game_adm_g10_staff_enrollment TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_adm_g10_pending_gm_grants, game_adm_g10_stats_receipts,
    game_adm_g10_admin_outbox TO oteryn_game_runtime;
GRANT INSERT, UPDATE ON game_adm_g10_capacity TO oteryn_game_runtime;
