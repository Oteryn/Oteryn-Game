-- GPO-5. An absent policy disables rescue for the Channel. Only Game control can
-- publish the destination policy, and Game runtime verifies it against the active map.
CREATE TABLE admin_character_rescue_destinations (
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    channel_id uuid NOT NULL CHECK (game_character_is_uuid_v7(channel_id)),
    destination_id text NOT NULL CHECK (destination_id ~ '^[a-z][a-z0-9_-]{0,63}$'),
    policy_revision numeric(20,0) NOT NULL CHECK (policy_revision BETWEEN 1 AND 18446744073709551615),
    server_digest bytea NOT NULL CHECK (octet_length(server_digest) = 32),
    map_digest bytea NOT NULL CHECK (octet_length(map_digest) = 32),
    tile_x integer NOT NULL,
    tile_y integer NOT NULL,
    tile_floor smallint NOT NULL CHECK (tile_floor BETWEEN 0 AND 15),
    PRIMARY KEY (world_id, channel_id, destination_id),
    CHECK (world_id <> channel_id)
);

CREATE FUNCTION game_admin_character_rescue_destination(p_world uuid, p_channel uuid, p_destination text)
RETURNS SETOF admin_character_rescue_destinations
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT * FROM public.admin_character_rescue_destinations
    WHERE world_id = p_world AND channel_id = p_channel AND destination_id = p_destination
    FOR SHARE
$$;

CREATE INDEX game_platform_enforcement_rescue_subject
    ON game_platform_enforcement_streams(account_id, character_id)
    WHERE profile IN ('JAIL','BAN_ACCOUNT','BAN_CHARACTER');

-- A new sanction and mutation of an existing sanction both conflict with this
-- cut. Retain the policy and projection locks until relocation commits.
CREATE FUNCTION game_admin_character_rescue_restrictions(p_account uuid, p_character uuid)
RETURNS TABLE (policy_revision text, stream_revision text)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    v_policy bigint;
    v_now bigint;
BEGIN
    LOCK TABLE public.game_account_sanction_projections, public.game_platform_enforcement_streams
        IN SHARE MODE NOWAIT;
    SELECT supported_policy_revision INTO v_policy
    FROM public.game_platform_enforcement_configuration
    CROSS JOIN public.game_platform_enforcement_cursor
    WHERE enabled AND NOT stream_stopped AND NOT reconcile_stopped
    FOR SHARE OF game_platform_enforcement_configuration, game_platform_enforcement_cursor;
    IF v_policy IS NULL THEN RETURN; END IF;
    v_now := public.game_platform_enforcement_now_ms();
    -- This profile has no confinement landing. Pending restrictions also deny
    -- placement, so a restriction becoming effective during COMMIT stays safe.
    IF EXISTS (
        SELECT FROM public.game_platform_enforcement_streams
        WHERE account_id=p_account AND (character_id=p_character OR character_id IS NULL)
          AND profile IN ('JAIL','BAN_ACCOUNT','BAN_CHARACTER') AND state IN ('ACTIVE','PENDING')
          AND (expires_at_ms IS NULL OR expires_at_ms > v_now)
    ) OR EXISTS (
        SELECT FROM public.game_account_sanction_projections
        WHERE account_id=p_account AND (character_id=p_character OR character_id IS NULL)
          AND kind IN (2,3,4) AND NOT revoked AND (ends_at_ms IS NULL OR ends_at_ms > v_now)
    ) THEN RETURN; END IF;
    RETURN QUERY SELECT v_policy::text, COALESCE(MAX(revision),0)::text FROM (
        SELECT decision_revision AS revision FROM public.game_platform_enforcement_streams
        WHERE account_id=p_account AND (character_id=p_character OR character_id IS NULL)
          AND profile IN ('JAIL','BAN_ACCOUNT','BAN_CHARACTER')
        UNION ALL
        SELECT decision_revision FROM public.game_account_sanction_projections
        WHERE account_id=p_account AND (character_id=p_character OR character_id IS NULL)
          AND kind IN (2,3,4)
    ) r;
END
$$;

-- Keep operation-specific decision evidence beside the base receipt. The deferred
-- reference makes a relocation audit without its durable receipt uncommittable.
CREATE TABLE admin_character_rescue_audit (
    issuer text NOT NULL CHECK (issuer <> ''),
    operation_id uuid PRIMARY KEY REFERENCES admin_node_receipts(operation_id) DEFERRABLE INITIALLY DEFERRED,
    intent_digest text NOT NULL CHECK (length(intent_digest) = 43),
    authorization_revision text NOT NULL CHECK (authorization_revision <> ''),
    preview_digest text NOT NULL CHECK (length(preview_digest) = 43),
    dry_run boolean NOT NULL,
    expires_at timestamptz NOT NULL,
    decision jsonb NOT NULL CHECK (jsonb_typeof(decision) = 'object')
);
CREATE INDEX admin_character_rescue_preview
    ON admin_character_rescue_audit (issuer, preview_digest) WHERE dry_run;

-- The database checks time when it decides COMMIT, after the node's last
-- round trip. A late transaction cannot publish a successful receipt.
CREATE FUNCTION game_admin_character_rescue_deadline() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF clock_timestamp() >= NEW.expires_at THEN
        RAISE EXCEPTION 'rescue authorization expired' USING ERRCODE = 'OTR05';
    END IF;
    RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER game_admin_character_rescue_deadline
    AFTER INSERT ON admin_character_rescue_audit DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_character_rescue_deadline();

REVOKE ALL ON admin_character_rescue_destinations, admin_character_rescue_audit FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_character_rescue_destination(uuid, uuid, text),
    game_admin_character_rescue_restrictions(uuid, uuid), game_admin_character_rescue_deadline() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_character_rescue_destination(uuid, uuid, text),
    game_admin_character_rescue_restrictions(uuid, uuid) TO oteryn_game_runtime;
GRANT SELECT, INSERT ON admin_character_rescue_audit TO oteryn_game_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON admin_character_rescue_destinations TO oteryn_game_control;
GRANT SELECT ON admin_character_rescue_audit TO oteryn_game_control;
