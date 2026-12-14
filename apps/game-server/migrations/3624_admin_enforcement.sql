-- ADM-G5 uses the existing immutable enforcement receipts and stream high-water.
ALTER TABLE game_platform_enforcement_streams
    DROP CONSTRAINT game_platform_enforcement_streams_profile_check,
    ALTER COLUMN character_id DROP NOT NULL,
    ALTER COLUMN expires_at_ms DROP NOT NULL,
    ALTER COLUMN reason_code DROP NOT NULL,
    ALTER COLUMN policy_revision DROP NOT NULL,
    ADD COLUMN admin_origin boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT game_platform_enforcement_streams_profile_check CHECK (
        (profile IN ('MUTE', 'JAIL') AND character_id IS NOT NULL AND expires_at_ms IS NOT NULL
            AND reason_code IS NOT NULL AND policy_revision IS NOT NULL)
        OR (admin_origin AND reason_code IS NULL AND policy_revision IS NULL AND (
            (profile = 'BAN_CHARACTER' AND character_id IS NOT NULL)
            OR (profile = 'BAN_ACCOUNT' AND character_id IS NULL)
            OR (profile = 'NOTATION' AND expires_at_ms IS NULL)
        ))
    );

CREATE INDEX game_enforcement_character_bans ON game_platform_enforcement_streams(character_id, account_id)
    WHERE profile = 'BAN_CHARACTER' AND state IN ('PENDING', 'ACTIVE');
CREATE INDEX game_enforcement_account_bans ON game_platform_enforcement_streams(account_id)
    WHERE profile = 'BAN_ACCOUNT' AND state IN ('PENDING', 'ACTIVE');

CREATE FUNCTION game_admin_enforcement_banned(p_account uuid, p_character uuid)
RETURNS boolean LANGUAGE sql VOLATILE SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT FROM public.game_platform_enforcement_streams s
        WHERE s.account_id = p_account AND (s.profile = 'BAN_ACCOUNT'
            OR (s.profile = 'BAN_CHARACTER' AND s.character_id = p_character))
          AND s.state IN ('PENDING', 'ACTIVE')
          AND s.effective_at_ms <= game_platform_enforcement_now_ms()
          AND (s.expires_at_ms IS NULL OR s.expires_at_ms > game_platform_enforcement_now_ms())
    )
$$;

-- Fresh and replacement admissions both insert a durable session. An already
-- revoked activity successor may be created solely for terminal cleanup.
CREATE FUNCTION game_admin_enforcement_admission_guard()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF NEW.session_state IN (1, 2) AND NOT NEW.security_revoked
        AND public.game_admin_enforcement_banned(NEW.account_id, NEW.character_id) THEN
        RAISE EXCEPTION 'admission fenced by enforcement decision' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_admin_enforcement_admission_guard BEFORE INSERT
    ON game_durability_reconnect_sessions FOR EACH ROW
    EXECUTE FUNCTION game_admin_enforcement_admission_guard();

-- Hold current recovery evidence in the same lock order as Platform decisions.
CREATE FUNCTION game_admin_enforcement_generation()
RETURNS bigint LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT recovery_generation::bigint FROM public.game_character_recovery_admissions
    ORDER BY recovery_generation DESC LIMIT 1 FOR SHARE
$$;

-- Cross-World account actions require authority over the whole live portfolio.
-- Take the session relation before the account guard, as admission does. NOWAIT
-- maps overlap with an admission or competing sanction to retryable ADM_BUSY.
CREATE FUNCTION game_admin_enforcement_target(
    p_account uuid, p_character uuid, p_worlds uuid[], p_protect_staff boolean
) RETURNS TABLE(target_account text, live_session boolean)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_account uuid;
BEGIN
    IF cardinality(p_worlds) = 0 THEN
        RETURN;
    END IF;
    IF p_character IS NULL THEN
        v_account := p_account;
    ELSE
        SELECT account_id INTO v_account FROM public.game_character_roots
        WHERE character_id = p_character;
    END IF;
    IF v_account IS NULL OR (p_account IS NOT NULL AND v_account <> p_account) THEN
        RETURN;
    END IF;

    LOCK TABLE public.game_durability_reconnect_sessions IN EXCLUSIVE MODE NOWAIT;
    PERFORM 1 FROM public.game_character_account_guards WHERE account_id = v_account FOR UPDATE NOWAIT;
    IF NOT FOUND THEN
        RETURN;
    END IF;
    IF NOT EXISTS (
        SELECT FROM public.game_character_roots r WHERE r.account_id = v_account AND r.lifecycle = 1
          AND (p_character IS NULL OR r.character_id = p_character) AND r.world_id = ANY(p_worlds)
    ) OR EXISTS (
        SELECT FROM public.game_character_roots r WHERE r.account_id = v_account AND r.lifecycle = 1
          AND (p_character IS NULL OR r.character_id = p_character) AND NOT (r.world_id = ANY(p_worlds))
    ) OR EXISTS (
        SELECT FROM public.game_durability_reconnect_sessions s
        WHERE s.account_id = v_account AND (p_character IS NULL OR s.character_id = p_character)
          AND s.session_state IN (1, 2) AND NOT (s.world_id = ANY(p_worlds))
    ) OR (p_protect_staff AND EXISTS (
        SELECT FROM public.game_staff_character_groups g
        JOIN public.game_staff_control_heads h USING (environment, activation_sha256)
        JOIN public.game_character_roots r USING (character_id)
        WHERE r.account_id = v_account AND (p_character IS NULL OR r.character_id = p_character)
    )) THEN
        RETURN;
    END IF;
    RETURN QUERY SELECT v_account::text, EXISTS (
        SELECT FROM public.game_durability_reconnect_sessions s
        WHERE s.account_id = v_account AND (p_character IS NULL OR s.character_id = p_character)
          AND s.session_state IN (1, 2) AND NOT s.security_revoked
    );
END
$$;

-- Use the terminal marker already consumed at live, reconnect and activity
-- return boundaries. It survives a subsequent revoke of the sanction stream.
CREATE FUNCTION game_admin_enforcement_fence(p_stream uuid, p_revision bigint, p_account uuid, p_character uuid)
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
              AND ((e.profile = 'BAN_CHARACTER' AND p_character IS NOT NULL)
                   OR (e.profile = 'BAN_ACCOUNT' AND p_character IS NULL))
        )
        RETURNING s.game_session_id
    )
    SELECT COALESCE(array_agg(game_session_id::text ORDER BY game_session_id), '{}') FROM changed
$$;

REVOKE ALL ON FUNCTION game_admin_enforcement_banned(uuid, uuid), game_admin_enforcement_admission_guard(),
    game_admin_enforcement_generation(), game_admin_enforcement_target(uuid, uuid, uuid[], boolean),
    game_admin_enforcement_fence(uuid, bigint, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_enforcement_banned(uuid, uuid) TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_admin_enforcement_generation(),
    game_admin_enforcement_target(uuid, uuid, uuid[], boolean),
    game_admin_enforcement_fence(uuid, bigint, uuid, uuid), game_platform_enforcement_now_ms()
    TO oteryn_game_admin_agent;
GRANT SELECT ON game_platform_enforcement_configuration TO oteryn_game_admin_agent;
GRANT SELECT, INSERT, UPDATE ON game_platform_enforcement_streams, game_platform_enforcement_receipts
    TO oteryn_game_admin_agent;
GRANT INSERT ON game_platform_enforcement_result_outbox, game_platform_enforcement_conflicts
    TO oteryn_game_admin_agent;
GRANT USAGE ON SEQUENCE game_platform_enforcement_result_outbox_delivery_position_seq
    TO oteryn_game_admin_agent;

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
       s.starts_at_ms, s.ends_at_ms, s.lifted_at_ms IS NOT NULL
FROM public.game_character_sanctions s JOIN admin_read.character_roots r USING (character_id)
UNION ALL
SELECT 'staff-ban/' || b.sanction_id || '/' || b.environment, b.sanction_id,
       NULL::uuid, b.account_id, NULL::uuid, 'account_ban',
       b.starts_at_ms, b.ends_at_ms, b.lifted_at_ms IS NOT NULL
FROM public.game_staff_bans b
UNION ALL
SELECT 'enforcement/' || e.sanction_stream_id, e.sanction_stream_id, e.character_id, e.account_id, r.world_id,
       CASE e.profile WHEN 'BAN_CHARACTER' THEN 'character_ban' WHEN 'BAN_ACCOUNT' THEN 'account_ban'
           ELSE lower(e.profile) END,
       e.effective_at_ms, e.expires_at_ms, e.state IN ('REVOKED', 'EXPIRED')
FROM public.game_platform_enforcement_streams e
LEFT JOIN admin_read.character_roots r ON r.character_id = e.character_id AND r.account_id = e.account_id
WHERE e.admin_origin AND (e.character_id IS NULL OR r.character_id IS NOT NULL);

-- Both receipt owners reserve the same request and operation identities.
CREATE TABLE admin_command_claims (
    operation_id uuid PRIMARY KEY,
    request_id uuid UNIQUE NOT NULL,
    binding text NOT NULL
);
REVOKE ALL ON admin_command_claims FROM PUBLIC;
GRANT SELECT (operation_id, request_id) ON admin_command_claims TO oteryn_game_runtime;
GRANT SELECT (operation_id, binding) ON admin_command_claims TO oteryn_game_admin_agent;
GRANT SELECT ON admin_command_claims TO oteryn_game_control;

INSERT INTO admin_command_claims(operation_id, request_id, binding)
SELECT admin_operation_id, (result->>'request_id')::uuid, params_digest
FROM admin_idempotency
UNION ALL
SELECT operation_id, request_id, binding
FROM admin_node_receipts;

CREATE FUNCTION game_admin_claim_command() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
BEGIN
    IF TG_TABLE_NAME = 'admin_node_receipts' THEN
        INSERT INTO public.admin_command_claims(operation_id,request_id,binding)
        VALUES(NEW.operation_id,NEW.request_id,NEW.binding);
    ELSE
        INSERT INTO public.admin_command_claims(operation_id,request_id,binding)
        VALUES(NEW.admin_operation_id,(NEW.result->>'request_id')::uuid,NEW.params_digest);
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION game_admin_claim_command() FROM PUBLIC;
CREATE TRIGGER game_admin_claim_command AFTER INSERT ON admin_idempotency
FOR EACH ROW EXECUTE FUNCTION game_admin_claim_command();
CREATE TRIGGER game_admin_claim_command AFTER INSERT ON admin_node_receipts
FOR EACH ROW EXECUTE FUNCTION game_admin_claim_command();

-- Journal dispatch before issuance so an agent restart can recover a lost reply.
CREATE TABLE admin_result_delivery (
    agent_id text NOT NULL,
    request_id uuid NOT NULL,
    request jsonb NOT NULL,
    binding text NOT NULL,
    body jsonb,
    retry_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (agent_id, request_id)
);
CREATE INDEX admin_result_delivery_due ON admin_result_delivery (agent_id, retry_at, request_id);
REVOKE ALL ON admin_result_delivery FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE, DELETE ON admin_result_delivery TO oteryn_game_admin_agent;
GRANT SELECT (operation_id, request_id, binding, receipt) ON admin_node_receipts TO oteryn_game_admin_agent;
