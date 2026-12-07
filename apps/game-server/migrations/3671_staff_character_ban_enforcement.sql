-- Native staff decisions keep their signed audit evidence and share the admission store.
CREATE FUNCTION game_staff_enforcement_id(p_kind text, p_environment text, p_sanction uuid)
RETURNS uuid LANGUAGE sql IMMUTABLE STRICT SET search_path = pg_catalog AS $$
    SELECT overlay(overlay(substr(encode(sha256(convert_to(
        'native-staff-' || p_kind || '/v1/' || p_environment || '/' || p_sanction::text, 'UTF8'
    )), 'hex'), 1, 32) placing '7' from 13) placing '8' from 17)::uuid
$$;

REVOKE ALL ON FUNCTION game_staff_enforcement_id(text, text, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_staff_enforcement_id(text, text, uuid)
    TO oteryn_game_runtime, oteryn_game_admin_read;

INSERT INTO game_platform_enforcement_streams (
    sanction_stream_id, decision_revision, profile, account_id, character_id, state,
    effective_at_ms, expires_at_ms, admin_origin
)
SELECT game_staff_enforcement_id('ban', environment, sanction_id),
       CASE WHEN lifted_at_ms IS NULL THEN 1 ELSE 2 END, 'BAN_CHARACTER',
       account_id, character_id, CASE WHEN lifted_at_ms IS NULL THEN 'ACTIVE' ELSE 'REVOKED' END,
       starts_at_ms, ends_at_ms, true
FROM game_staff_bans;

CREATE FUNCTION game_staff_ban_write_enforcement() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
DECLARE
    v_stream uuid := public.game_staff_enforcement_id('ban', NEW.environment, NEW.sanction_id);
BEGIN
    -- The existing BEFORE trigger verifies the signed operation, window and audit binding.
    IF TG_OP = 'INSERT' THEN
        INSERT INTO public.game_platform_enforcement_streams (
            sanction_stream_id, decision_revision, profile, account_id, character_id, state,
            effective_at_ms, expires_at_ms, admin_origin
        ) VALUES (v_stream, 1, 'BAN_CHARACTER', NEW.account_id, NEW.character_id, 'ACTIVE',
                  NEW.starts_at_ms, NEW.ends_at_ms, true);
    ELSE
        IF NOT EXISTS (
            SELECT FROM public.game_staff_operations o
            WHERE o.environment = NEW.environment AND o.operation_id = NEW.lift_operation_id
              AND o.target_character_id = NEW.character_id
        ) THEN
            RAISE EXCEPTION 'staff lift belongs to another Character' USING ERRCODE = '23514';
        END IF;
        UPDATE public.game_platform_enforcement_streams e
        SET state = 'REVOKED', decision_revision = e.decision_revision + 1
        WHERE e.sanction_stream_id = v_stream AND e.profile = 'BAN_CHARACTER'
          AND e.account_id = NEW.account_id AND e.character_id = NEW.character_id
          AND e.state IN ('PENDING', 'ACTIVE');
        IF NOT FOUND THEN
            RAISE EXCEPTION 'staff lift has no active enforcement stream' USING ERRCODE = '23514';
        END IF;
    END IF;
    RETURN NULL;
END
$$;

REVOKE ALL ON FUNCTION game_staff_ban_write_enforcement() FROM PUBLIC;
CREATE TRIGGER game_staff_ban_write_enforcement
    AFTER INSERT OR UPDATE ON game_staff_bans
    FOR EACH ROW EXECUTE FUNCTION game_staff_ban_write_enforcement();

CREATE OR REPLACE FUNCTION game_staff_disconnect_bound() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
DECLARE
    o public.game_staff_operations;
BEGIN
    SELECT * INTO STRICT o FROM public.game_staff_operations
    WHERE environment = NEW.environment AND operation_id = NEW.operation_id;
    IF o.created_xact_id <> pg_current_xact_id() OR o.result <> 1
        OR o.kind NOT IN ('KICK', 'BAN') OR NOT EXISTS (
            SELECT FROM public.game_durability_reconnect_sessions s
            WHERE s.game_session_id = NEW.game_session_id AND s.session_state IN (1, 2)
              AND s.character_id = o.target_character_id
        ) THEN
        RAISE EXCEPTION 'disconnect lacks atomic captured target session' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;

-- Terminal activity returns consume captured sessions after a ban is lifted as well.
CREATE OR REPLACE FUNCTION game_activity_runtime_return_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$ BEGIN
PERFORM 1 FROM game_activity_handoff_participants p
JOIN game_activity_handoff_groups g ON g.handoff_id = p.handoff_id
JOIN game_activity_runtime_placements q ON (q.handoff_id,q.character_id)=(p.handoff_id,p.character_id)
JOIN game_durability_reconnect_sessions s ON s.game_session_id = NEW.source_game_session_id
JOIN game_durability_reconnect_sessions d ON d.game_session_id = NEW.destination_game_session_id
WHERE p.handoff_id = NEW.handoff_id AND p.character_id = NEW.character_id AND g.state = 2
AND s.game_session_id = p.destination_game_session_id
AND s.character_id = p.character_id AND s.account_id = p.account_id
AND s.runtime_scope_kind = 2 AND s.runtime_scope_instance_id = g.instance_id
AND s.world_id = g.world_id AND s.runtime_scope_world_id = g.world_id
AND s.scope_ownership_generation = g.ownership_generation
AND s.current_generation = NEW.source_connection_generation
AND s.character_lease_generation = NEW.source_lease_generation
AND s.session_state = 3 AND s.current_transport_ref IS NULL AND s.prepared_attempt_ref IS NULL
AND d.character_id = p.character_id AND d.account_id = p.account_id
AND d.world_id = p.world_id AND d.runtime_scope_world_id = p.world_id
AND d.runtime_scope_kind = 1 AND d.runtime_scope_channel_id = p.origin_channel_id
AND d.runtime_scope_instance_id IS NULL AND d.runtime_scope_house_key IS NULL AND d.origin_channel_id IS NULL
AND d.scope_ownership_generation = NEW.destination_ownership_generation
AND d.character_lease_generation = NEW.source_lease_generation + 1 AND d.current_generation = 1
AND (NEW.return_coordinate_frame_digest,NEW.return_map_revision_digest,NEW.return_server_artifact_digest)
=(q.exit_coordinate_frame_digest,q.exit_map_revision_digest,q.exit_server_artifact_digest)
AND (NEW.reason=5 OR (NEW.return_x,NEW.return_y,NEW.return_floor)=(q.exit_x,q.exit_y,q.exit_floor))
FOR SHARE OF p, g, q, s, d;
IF NOT FOUND THEN
RAISE EXCEPTION 'activity return requires its terminal source and fresh origin destination' USING ERRCODE = '23514';
END IF;
IF NEW.reason=7 THEN
PERFORM 1 FROM game_durability_reconnect_sessions d
WHERE d.game_session_id=NEW.destination_game_session_id AND d.session_state=2
AND d.current_transport_ref=NEW.destination_transport_ref
AND d.control_loss_epoch IS NULL AND d.original_grace_deadline IS NULL
FOR SHARE OF d;
IF NOT FOUND THEN
RAISE EXCEPTION 'idle activity logout requires its active fresh destination' USING ERRCODE='23514';
END IF;
END IF;
IF NEW.reason IN (8,10) THEN
PERFORM 1 FROM game_durability_transport_ref_reservations t
JOIN game_durability_reconnect_sessions d ON d.game_session_id=NEW.destination_game_session_id
WHERE t.transport_ref=NEW.release_transport_ref AND t.game_session_id=NEW.source_game_session_id
AND d.session_state=2 AND d.current_transport_ref=NEW.destination_transport_ref
AND d.control_loss_epoch IS NULL AND d.original_grace_deadline IS NULL
FOR SHARE OF t,d;
IF NOT FOUND THEN
RAISE EXCEPTION 'abandoned activity return requires its exact issued transport and active fresh destination' USING ERRCODE='23514';
END IF;
END IF;
IF NEW.reason=10 THEN
PERFORM 1 FROM game_durability_reconnect_sessions s
WHERE s.game_session_id=NEW.source_game_session_id AND (
EXISTS (SELECT 1 FROM game_staff_disconnects k WHERE k.game_session_id=s.game_session_id)
OR game_security_session_revoked(s.game_session_id))
FOR SHARE OF s;
IF NOT FOUND THEN
RAISE EXCEPTION 'staff activity return requires its independent signed decision' USING ERRCODE='23514';
END IF;
END IF;
IF NEW.reason=9 THEN
PERFORM 1 FROM game_durability_reconnect_sessions s
JOIN game_durability_reconnect_sessions d ON d.game_session_id=NEW.destination_game_session_id
JOIN game_durability_admission_lifecycle_receipts l
ON l.operation_key=convert_to('owning-loss-v1','UTF8')||uuid_send(s.game_session_id)
||decode(lpad(to_hex(trunc(NEW.release_loss_epoch/4294967296)::bigint),8,'0')
||lpad(to_hex(mod(NEW.release_loss_epoch,4294967296)::bigint),8,'0'),'hex')
WHERE s.game_session_id=NEW.source_game_session_id AND s.control_loss_epoch=NEW.release_loss_epoch
AND s.original_grace_deadline>NEW.returned_at/1000
AND d.session_state=1 AND d.current_transport_ref IS NULL
AND d.original_grace_deadline=s.original_grace_deadline AND d.control_loss_epoch=1
FOR SHARE OF s,d,l;
IF NOT FOUND THEN
RAISE EXCEPTION 'activity capability mismatch requires its recorded epoch and inherited grace' USING ERRCODE='23514';
END IF;
END IF;
IF NEW.reason=11 THEN
PERFORM 1 FROM game_durability_reconnect_sessions s
JOIN game_durability_reconnect_sessions d ON d.game_session_id=NEW.destination_game_session_id
JOIN game_durability_admission_lifecycle_receipts l
ON l.operation_key=convert_to('owning-loss-v1','UTF8')||uuid_send(s.game_session_id)
||decode(lpad(to_hex(trunc(NEW.release_loss_epoch/4294967296)::bigint),8,'0')
||lpad(to_hex(mod(NEW.release_loss_epoch,4294967296)::bigint),8,'0'),'hex')
WHERE s.game_session_id=NEW.source_game_session_id AND s.control_loss_epoch=NEW.release_loss_epoch
AND d.session_state=1 AND d.current_transport_ref IS NULL
AND d.original_grace_deadline=s.original_grace_deadline AND d.control_loss_epoch=1
AND (EXISTS(SELECT 1 FROM game_staff_disconnects k WHERE k.game_session_id=s.game_session_id)
OR game_security_session_revoked(s.game_session_id))
FOR SHARE OF s,d,l;
IF NOT FOUND THEN
RAISE EXCEPTION 'staff activity loss return requires its signed disconnect, recorded epoch and inherited grace' USING ERRCODE='23514';
END IF;
END IF;
IF NEW.reason=6 AND NEW.command_id IS NULL THEN
PERFORM 1 FROM game_durability_reconnect_sessions s
JOIN game_durability_reconnect_sessions d ON d.game_session_id=NEW.destination_game_session_id
WHERE s.game_session_id=NEW.source_game_session_id AND s.control_loss_epoch IS NOT NULL
AND s.original_grace_deadline IS NOT NULL AND s.original_grace_deadline<=NEW.returned_at/1000
AND NEW.destination_transport_ref IS NULL AND d.current_transport_ref IS NULL
AND d.control_loss_epoch IS NOT NULL AND d.original_grace_deadline=s.original_grace_deadline
FOR SHARE OF s,d;
IF NOT FOUND THEN
RAISE EXCEPTION 'autonomous activity logout requires its recorded expired loss' USING ERRCODE='23514';
END IF;
END IF;
IF NEW.reason=5 THEN
PERFORM 1 FROM game_character_pending_respawns p
JOIN game_character_death_receipts d ON (d.death_occurrence_id,d.character_id,d.respawn_position)
=(p.death_occurrence_id,p.character_id,p.respawn_position)
JOIN game_activity_handoff_groups g ON g.handoff_id=NEW.handoff_id
WHERE p.character_id=NEW.character_id AND p.death_occurrence_id=NEW.death_occurrence_id
AND d.death_scope_kind=2 AND d.death_world_id=g.world_id AND d.death_instance_id=g.instance_id
AND d.death_scope_generation=g.ownership_generation
AND p.respawn_position=int4send(NEW.return_x)||int4send(NEW.return_y)||int2send(NEW.return_floor)
AND game_player_death_items_complete(p.death_occurrence_id)
FOR SHARE OF p,d,g;
IF NOT FOUND THEN
RAISE EXCEPTION 'activity death return requires its complete retained death and pending temple' USING ERRCODE='23514';
END IF;
END IF;
RETURN NULL;
END; $$;

-- Native mutes affect spells as well as chat. Keep that local profile distinct
-- from the MUTE command profile on the frozen Platform stream.
ALTER TABLE game_platform_enforcement_streams
    ADD COLUMN native_staff_environment text,
    ADD COLUMN admin_staff_action text,
    ADD COLUMN staff_warning_text text,
    DROP CONSTRAINT game_platform_enforcement_streams_profile_check,
    ADD CONSTRAINT game_platform_enforcement_streams_profile_check CHECK (
        (profile = 'STAFF_MUTE' AND native_staff_environment IS NOT NULL AND NOT admin_origin
            AND character_id IS NOT NULL AND expires_at_ms IS NOT NULL
            AND reason_code IS NULL AND policy_revision IS NULL)
        OR (native_staff_environment IS NULL AND (
            (profile IN ('MUTE', 'JAIL') AND character_id IS NOT NULL AND expires_at_ms IS NOT NULL
                AND reason_code IS NOT NULL AND policy_revision IS NOT NULL)
            OR (admin_origin AND reason_code IS NULL AND policy_revision IS NULL AND (
                (profile IN ('BAN_CHARACTER', 'NAMELOCK') AND character_id IS NOT NULL)
                OR (profile = 'BAN_ACCOUNT' AND character_id IS NULL)
                OR (profile IN ('NOTATION', 'STAFF_WARNING') AND expires_at_ms IS NULL)
                OR (profile = 'ACCOUNT_BAN_REQUEST' AND character_id IS NULL AND state = 'PENDING')
            ))
        ))
    ),
    ADD CONSTRAINT game_enforcement_staff_action_check CHECK (
        CASE
          WHEN profile = 'STAFF_WARNING' THEN
            admin_staff_action IS NOT DISTINCT FROM 'warning' AND staff_warning_text IS NOT NULL
              AND octet_length(staff_warning_text) BETWEEN 1 AND 255
              AND staff_warning_text !~ '[[:cntrl:]]'
          WHEN profile = 'ACCOUNT_BAN_REQUEST' THEN
            admin_staff_action IS NOT NULL AND admin_staff_action IN ('ban', 'unban', 'legacy_ban', 'legacy_unban')
              AND staff_warning_text IS NULL
          WHEN profile = 'NAMELOCK' THEN
            admin_staff_action IS NOT NULL AND admin_staff_action IN ('namelock', 'unban')
              AND staff_warning_text IS NULL
          ELSE staff_warning_text IS NULL AND (
            admin_staff_action IS NULL OR (
                admin_origin AND (
                    (profile = 'BAN_CHARACTER' AND admin_staff_action IN ('ban', 'unban'))
                    OR (profile = 'NOTATION' AND admin_staff_action = 'notation')
                )
            )
          )
        END
    );

-- Historical ADM rows remain readable. Any writer running across the
-- cutover must use the pending handoff for a new Platform account decision.
ALTER TABLE game_platform_enforcement_streams
    ADD CONSTRAINT game_enforcement_no_legacy_account_write
    CHECK (profile <> 'BAN_ACCOUNT') NOT VALID;

CREATE UNIQUE INDEX game_enforcement_staff_account_revision
    ON game_platform_enforcement_streams(account_id, decision_revision)
    WHERE admin_staff_action IN ('warning','notation','namelock','ban','unban');
CREATE INDEX game_enforcement_namelock ON game_platform_enforcement_streams(character_id, account_id)
    WHERE profile = 'NAMELOCK' AND state IN ('PENDING', 'ACTIVE');
CREATE INDEX game_enforcement_pending_staff_warning
    ON game_platform_enforcement_streams(account_id, decision_revision)
    WHERE profile = 'STAFF_WARNING' AND state = 'PENDING';

CREATE INDEX game_enforcement_native_mute ON game_platform_enforcement_streams(character_id, expires_at_ms DESC)
    WHERE profile = 'STAFF_MUTE' AND state = 'ACTIVE';

INSERT INTO game_platform_enforcement_streams (
    sanction_stream_id, decision_revision, profile, account_id, character_id, state,
    effective_at_ms, expires_at_ms, native_staff_environment
)
SELECT game_staff_enforcement_id('mute', s.environment, s.sanction_id),
       CASE WHEN s.lifted_at_ms IS NULL THEN 1 ELSE 2 END, 'STAFF_MUTE',
       r.account_id, s.character_id, CASE WHEN s.lifted_at_ms IS NULL THEN 'ACTIVE' ELSE 'REVOKED' END,
       s.starts_at_ms, s.ends_at_ms, s.environment
FROM game_character_sanctions s
JOIN game_character_roots r USING (character_id);

CREATE FUNCTION game_staff_mute_write_enforcement() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
DECLARE
    v_stream uuid := public.game_staff_enforcement_id('mute', NEW.environment, NEW.sanction_id);
BEGIN
    -- The existing BEFORE trigger verifies the signed sanction or lift binding.
    IF TG_OP = 'INSERT' THEN
        INSERT INTO public.game_platform_enforcement_streams (
            sanction_stream_id, decision_revision, profile, account_id, character_id, state,
            effective_at_ms, expires_at_ms, native_staff_environment
        )
        SELECT v_stream, 1, 'STAFF_MUTE', r.account_id, NEW.character_id, 'ACTIVE',
               NEW.starts_at_ms, NEW.ends_at_ms, NEW.environment
        FROM public.game_character_roots r
        WHERE r.character_id = NEW.character_id;
    ELSE
        UPDATE public.game_platform_enforcement_streams e
        SET state = 'REVOKED', decision_revision = e.decision_revision + 1
        WHERE e.sanction_stream_id = v_stream AND e.profile = 'STAFF_MUTE'
          AND e.native_staff_environment = NEW.environment AND e.character_id = NEW.character_id
          AND e.state = 'ACTIVE';
    END IF;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'staff mute or lift has no matching enforcement subject' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END
$$;

REVOKE ALL ON FUNCTION game_staff_mute_write_enforcement() FROM PUBLIC;
CREATE TRIGGER game_staff_mute_write_enforcement
    AFTER INSERT OR UPDATE ON game_character_sanctions
    FOR EACH ROW EXECUTE FUNCTION game_staff_mute_write_enforcement();

CREATE OR REPLACE FUNCTION game_admin_enforcement_banned(p_account uuid, p_character uuid)
RETURNS boolean LANGUAGE sql VOLATILE SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT FROM public.game_platform_enforcement_streams s
        WHERE s.account_id = p_account AND s.character_id = p_character
          AND s.profile IN ('BAN_CHARACTER', 'NAMELOCK')
          AND s.state IN ('PENDING', 'ACTIVE')
          AND s.effective_at_ms <= game_platform_enforcement_now_ms()
          AND (s.expires_at_ms IS NULL OR s.expires_at_ms > game_platform_enforcement_now_ms())
    )
$$;

CREATE OR REPLACE FUNCTION game_admin_enforcement_fence(p_stream uuid, p_revision bigint, p_account uuid, p_character uuid)
RETURNS text[] LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    WITH changed AS (
        UPDATE public.game_durability_reconnect_sessions s SET security_revoked = true
        WHERE s.account_id = p_account AND (p_character IS NULL OR s.character_id = p_character)
        AND s.session_state IN (1, 2) AND NOT s.security_revoked
        AND EXISTS (
            SELECT FROM public.game_platform_enforcement_streams e
            WHERE e.sanction_stream_id = p_stream AND e.decision_revision = p_revision
              AND e.account_id = p_account AND e.character_id IS NOT DISTINCT FROM p_character
              AND e.admin_origin AND e.state = 'ACTIVE'
              AND e.effective_at_ms <= game_platform_enforcement_now_ms()
              AND (e.expires_at_ms IS NULL OR e.expires_at_ms > game_platform_enforcement_now_ms())
              AND e.profile IN ('BAN_CHARACTER', 'NAMELOCK') AND p_character IS NOT NULL
        )
        RETURNING s.game_session_id
    )
    SELECT COALESCE(array_agg(game_session_id::text ORDER BY game_session_id), '{}') FROM changed
$$;

-- An account with an existing portfolio must pass the ordinary scope check.
-- Serialize requests for an unseen account with each other and with admission.
CREATE FUNCTION game_admin_staff_unseen_account(p_account uuid)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    LOCK TABLE public.game_durability_reconnect_sessions IN EXCLUSIVE MODE NOWAIT;
    PERFORM 1 FROM public.game_character_account_guards WHERE account_id = p_account FOR UPDATE NOWAIT;
    RETURN NOT EXISTS (
        SELECT FROM public.game_character_roots WHERE account_id = p_account AND lifecycle = 1
    ) AND NOT EXISTS (
        SELECT FROM public.game_durability_reconnect_sessions WHERE account_id = p_account AND session_state IN (1, 2)
    );
END
$$;
REVOKE ALL ON FUNCTION game_admin_staff_unseen_account(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_staff_unseen_account(uuid) TO oteryn_game_admin_agent;

-- The deciding owner has already locked the target and admission relations.
-- Return only the identities and current generations required for effect previews.
CREATE FUNCTION game_admin_staff_sessions(p_account uuid, p_character uuid)
RETURNS TABLE(game_session_id text, generation text)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT s.game_session_id::text, s.current_generation::text
    FROM public.game_durability_reconnect_sessions s
    WHERE s.account_id = p_account AND s.character_id = p_character
      AND s.session_state IN (1, 2) AND NOT s.security_revoked
    ORDER BY s.game_session_id
$$;
REVOKE ALL ON FUNCTION game_admin_staff_sessions(uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_staff_sessions(uuid, uuid) TO oteryn_game_admin_agent;

-- Show the current restriction once it has an enforcement stream.
CREATE OR REPLACE VIEW admin_read.sanctions AS
SELECT 'platform/' || p.sanction_stream_id AS key, p.sanction_stream_id AS id,
       p.character_id, p.account_id, r.world_id,
       (ARRAY['mute','jail','character_ban','account_ban','namelock','notation'])[p.kind] AS kind,
       p.starts_at_ms, p.ends_at_ms, p.revoked AS lifted
FROM public.game_account_sanction_projections p
LEFT JOIN admin_read.character_roots r ON r.character_id = p.character_id AND r.account_id = p.account_id
WHERE p.character_id IS NULL OR r.character_id IS NOT NULL
UNION ALL
SELECT 'staff/' || s.sanction_id || '/' || s.environment, s.sanction_id,
       s.character_id, r.account_id, r.world_id, 'mute',
       COALESCE(m.effective_at_ms, s.starts_at_ms), COALESCE(m.expires_at_ms, s.ends_at_ms),
       COALESCE(m.state IN ('REVOKED', 'EXPIRED'), s.lifted_at_ms IS NOT NULL)
FROM public.game_character_sanctions s JOIN admin_read.character_roots r USING (character_id)
LEFT JOIN public.game_platform_enforcement_streams m
  ON m.sanction_stream_id = public.game_staff_enforcement_id('mute', s.environment, s.sanction_id)
  AND m.profile = 'STAFF_MUTE' AND m.character_id = s.character_id AND m.account_id = r.account_id
UNION ALL
SELECT 'staff-ban/' || b.sanction_id || '/' || b.environment, b.sanction_id,
       NULL::uuid, b.account_id, NULL::uuid, 'account_ban',
       b.starts_at_ms, b.ends_at_ms, b.lifted_at_ms IS NOT NULL
FROM public.game_staff_bans b
WHERE NOT EXISTS (
    SELECT FROM public.game_platform_enforcement_streams e
    WHERE e.sanction_stream_id = public.game_staff_enforcement_id('ban', b.environment, b.sanction_id)
)
UNION ALL
SELECT 'enforcement/' || e.sanction_stream_id, e.sanction_stream_id, e.character_id, e.account_id, r.world_id,
       CASE e.profile WHEN 'BAN_CHARACTER' THEN 'character_ban' WHEN 'BAN_ACCOUNT' THEN 'account_ban'
           ELSE lower(e.profile) END,
       e.effective_at_ms, e.expires_at_ms, e.state IN ('REVOKED', 'EXPIRED')
FROM public.game_platform_enforcement_streams e
LEFT JOIN admin_read.character_roots r ON r.character_id = e.character_id AND r.account_id = e.account_id
WHERE e.admin_origin AND e.profile NOT IN ('ACCOUNT_BAN_REQUEST', 'BAN_ACCOUNT')
  AND e.profile <> 'STAFF_WARNING' AND (e.character_id IS NULL OR r.character_id IS NOT NULL);


-- Keep the Platform account-ban cut in the existing revocation journal.
CREATE INDEX game_security_revocations_account_ban
    ON game_security_revocations(account_id, effective_at_ms DESC) WHERE cause = 3;
