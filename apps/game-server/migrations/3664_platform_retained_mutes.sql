-- A future-effective MUTE replacement advances the stream high-water immediately.
-- Preserve the preceding effective window until its own end or the new start.
CREATE TABLE game_platform_enforcement_retained_mutes (
    sanction_stream_id UUID PRIMARY KEY
        REFERENCES game_platform_enforcement_streams(sanction_stream_id) ON DELETE CASCADE,
    decision_revision BIGINT NOT NULL CHECK (decision_revision > 0),
    effective_at_ms BIGINT NOT NULL CHECK (effective_at_ms > 0),
    expires_at_ms BIGINT NOT NULL CHECK (expires_at_ms > effective_at_ms)
);

REVOKE ALL ON game_platform_enforcement_retained_mutes FROM PUBLIC, oteryn_game_control;
GRANT SELECT, INSERT, UPDATE, DELETE ON game_platform_enforcement_retained_mutes TO oteryn_game_runtime;
GRANT SELECT ON game_platform_enforcement_retained_mutes TO oteryn_game_control;

-- Default-off World policy. A populated row authorizes the owning runtime
-- to qualify these positions against the pinned map for the exact Channel.
CREATE TABLE game_platform_enforcement_jail_worlds (
    world_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(world_id)),
    jail_x INTEGER NOT NULL,
    jail_y INTEGER NOT NULL,
    jail_floor SMALLINT NOT NULL,
    temple_x INTEGER NOT NULL,
    temple_y INTEGER NOT NULL,
    temple_floor SMALLINT NOT NULL,
    CHECK ((jail_x, jail_y, jail_floor) <> (temple_x, temple_y, temple_floor))
);

CREATE TABLE game_platform_enforcement_retained_jails (
    sanction_stream_id UUID PRIMARY KEY
        REFERENCES game_platform_enforcement_streams(sanction_stream_id) ON DELETE CASCADE,
    decision_revision BIGINT NOT NULL CHECK (decision_revision > 0),
    effective_at_ms BIGINT NOT NULL CHECK (effective_at_ms > 0),
    expires_at_ms BIGINT NOT NULL CHECK (expires_at_ms > effective_at_ms)
);

-- The release obligation follows the Character across logout. It is consumed
-- only with the fenced durable placement at the temple.
CREATE TABLE game_platform_enforcement_jail_releases (
    character_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(character_id)),
    account_id UUID NOT NULL CHECK (game_character_is_uuid_v7(account_id))
);

-- An exact command acknowledgement from the current physical owner.
CREATE TABLE game_platform_enforcement_jail_acks (
    operation_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(operation_id)),
    game_session_id UUID NOT NULL CHECK (game_character_is_uuid_v7(game_session_id)),
    connection_generation NUMERIC(20, 0) NOT NULL CHECK (connection_generation > 0)
);

CREATE INDEX game_platform_enforcement_jail_character
    ON game_platform_enforcement_streams(character_id, decision_revision)
    WHERE profile = 'JAIL';

CREATE FUNCTION game_platform_enforcement_jail_active(p_character UUID, p_account UUID, p_now BIGINT)
RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT FROM public.game_platform_enforcement_streams s
        LEFT JOIN public.game_platform_enforcement_retained_jails prior
          ON prior.sanction_stream_id = s.sanction_stream_id
         AND prior.decision_revision = s.decision_revision
        WHERE s.character_id = p_character AND s.account_id = p_account
          AND s.profile = 'JAIL' AND s.state IN ('PENDING', 'ACTIVE')
          AND CASE WHEN s.effective_at_ms <= p_now THEN s.expires_at_ms > p_now
                   ELSE prior.effective_at_ms <= p_now AND prior.expires_at_ms > p_now END
    )
$$;

-- Read and hold the configured position without granting a runtime writer
-- authority to change World policy.
CREATE FUNCTION game_platform_enforcement_jail_world(p_world UUID)
RETURNS SETOF game_platform_enforcement_jail_worlds
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT * FROM public.game_platform_enforcement_jail_worlds
    WHERE world_id = p_world FOR SHARE
$$;
REVOKE ALL ON FUNCTION game_platform_enforcement_jail_world(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_platform_enforcement_jail_world(UUID) TO oteryn_game_runtime;

-- Admission and transfer writers serialize on the reconnect relation with the
-- stream decision. This prevents a pending Channel effect from escaping to a
-- private scope before the Channel owner has installed physical confinement.
CREATE FUNCTION game_platform_enforcement_jail_scope_guard()
RETURNS TRIGGER LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF NEW.runtime_scope_kind = 2 AND NEW.session_state IN (1, 2)
       AND (public.game_platform_enforcement_jail_active(
           NEW.character_id, NEW.account_id, public.game_platform_enforcement_now_ms())
           OR EXISTS (SELECT FROM public.game_platform_enforcement_jail_releases
                     WHERE character_id = NEW.character_id AND account_id = NEW.account_id))
       THEN RAISE EXCEPTION 'private custody unavailable while jailed' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_platform_enforcement_jail_scope_guard
    BEFORE INSERT OR UPDATE OF runtime_scope_kind ON game_durability_reconnect_sessions
    FOR EACH ROW EXECUTE FUNCTION game_platform_enforcement_jail_scope_guard();

REVOKE ALL ON game_platform_enforcement_jail_worlds, game_platform_enforcement_retained_jails,
    game_platform_enforcement_jail_releases, game_platform_enforcement_jail_acks FROM PUBLIC, oteryn_game_control;
GRANT SELECT ON game_platform_enforcement_jail_worlds TO oteryn_game_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON game_platform_enforcement_retained_jails,
    game_platform_enforcement_jail_releases, game_platform_enforcement_jail_acks TO oteryn_game_runtime;
GRANT SELECT ON game_platform_enforcement_jail_worlds, game_platform_enforcement_retained_jails,
    game_platform_enforcement_jail_releases, game_platform_enforcement_jail_acks TO oteryn_game_control;
REVOKE ALL ON FUNCTION game_platform_enforcement_jail_active(UUID, UUID, BIGINT),
    game_platform_enforcement_jail_scope_guard() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_platform_enforcement_jail_active(UUID, UUID, BIGINT),
    game_platform_enforcement_jail_scope_guard() TO oteryn_game_runtime;
