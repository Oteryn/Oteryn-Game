-- Apply in oteryn_analytics with a provisioning credential, never in Game.
SET LOCAL search_path = pg_catalog;

DO $$
DECLARE
    group_name text;
BEGIN
    FOREACH group_name IN ARRAY ARRAY[
        'oteryn_analytics_writer', 'oteryn_analytics_reader', 'oteryn_analytics_curated'
    ] LOOP
        IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = group_name) THEN
            BEGIN
                EXECUTE format('CREATE ROLE %I NOLOGIN NOINHERIT', group_name);
            EXCEPTION WHEN duplicate_object OR unique_violation THEN
                -- Roles are cluster-wide, including across integration databases.
                NULL;
            END;
        END IF;
        IF EXISTS (
            SELECT FROM pg_roles AS r
            WHERE r.rolname = group_name
              AND (r.rolcanlogin OR r.rolinherit OR r.rolsuper OR r.rolcreaterole
                   OR r.rolcreatedb OR r.rolreplication OR r.rolbypassrls
                   OR EXISTS (SELECT FROM pg_auth_members WHERE member = r.oid))
        ) THEN
            RAISE EXCEPTION 'unsafe analytics role: %', group_name;
        END IF;
    END LOOP;
END
$$;

CREATE SCHEMA analytics_internal;
CREATE SCHEMA analytics_private;
CREATE SCHEMA analytics_rollup;
CREATE SCHEMA analytics_curated;
REVOKE ALL ON SCHEMA analytics_internal, analytics_private, analytics_rollup, analytics_curated FROM PUBLIC;
GRANT USAGE ON SCHEMA analytics_internal, analytics_private, analytics_rollup TO oteryn_analytics_writer;
GRANT USAGE ON SCHEMA analytics_rollup TO oteryn_analytics_reader;
GRANT USAGE ON SCHEMA analytics_curated TO oteryn_analytics_curated;

CREATE TABLE analytics_internal.key_epochs (
    epoch bigint PRIMARY KEY CHECK (epoch > 0),
    key_check bytea NOT NULL CHECK (octet_length(key_check) = 32)
);
CREATE TABLE analytics_internal.spool_checkpoint (
    stream_id uuid PRIMARY KEY,
    node_id uuid NOT NULL,
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    epoch bigint NOT NULL REFERENCES analytics_internal.key_epochs,
    sequence bigint NOT NULL DEFAULT 0 CHECK (sequence >= 0),
    queue_full bigint NOT NULL DEFAULT 0 CHECK (queue_full >= 0),
    spool_full bigint NOT NULL DEFAULT 0 CHECK (spool_full >= 0),
    publish_failed bigint NOT NULL DEFAULT 0 CHECK (publish_failed >= 0),
    invalid bigint NOT NULL DEFAULT 0 CHECK (invalid >= 0),
    unsupported bigint NOT NULL DEFAULT 0 CHECK (unsupported >= 0),
    observed_through_ms bigint,
    heartbeat_ms bigint,
    closed boolean NOT NULL DEFAULT false,
    CHECK (world_id <> channel_id)
);
CREATE INDEX spool_checkpoint_epoch ON analytics_internal.spool_checkpoint(epoch);
CREATE INDEX spool_checkpoint_world ON analytics_internal.spool_checkpoint(world_id, stream_id);

CREATE TABLE analytics_internal.spool_receipt (
    stream_id uuid NOT NULL REFERENCES analytics_internal.spool_checkpoint,
    event_id uuid NOT NULL,
    digest bytea NOT NULL CHECK (octet_length(digest) = 32),
    PRIMARY KEY (stream_id, event_id)
);

-- The worker can issue mappings but cannot read them. A privileged purpose-
-- authorized, audited re-link procedure is a separate ADM-G15 deliverable.
CREATE TABLE analytics_private.identity_map (
    epoch bigint NOT NULL REFERENCES analytics_internal.key_epochs,
    actor_kind text NOT NULL CHECK (actor_kind IN ('account', 'character')),
    binding bytea NOT NULL CHECK (octet_length(binding) = 32),
    analytics_actor_id uuid NOT NULL UNIQUE DEFAULT uuidv7(),
    operational_id uuid NOT NULL,
    PRIMARY KEY (epoch, actor_kind, binding)
);

-- Issuance reveals only the UUID bound to the exact keyed input and actor.
-- Re-linking by UUID requires a separate audited procedure.
CREATE FUNCTION analytics_private.issue_actor(
    p_epoch bigint, p_kind text, p_binding bytea, p_operational_id uuid
) RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
DECLARE
    actor_id uuid;
BEGIN
    INSERT INTO analytics_private.identity_map (epoch, actor_kind, binding, operational_id)
    VALUES (p_epoch, p_kind, p_binding, p_operational_id)
    ON CONFLICT DO NOTHING;
    SELECT analytics_actor_id INTO STRICT actor_id
    FROM analytics_private.identity_map
    WHERE epoch = p_epoch AND actor_kind = p_kind AND binding = p_binding
        AND operational_id = p_operational_id;
    RETURN actor_id;
END
$$;
REVOKE ALL ON FUNCTION analytics_private.issue_actor(bigint, text, bytea, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_private.issue_actor(bigint, text, bytea, uuid)
    TO oteryn_analytics_writer;

CREATE TABLE analytics_internal.fact_session (
    stream_id uuid NOT NULL REFERENCES analytics_internal.spool_checkpoint,
    session_key bytea NOT NULL CHECK (octet_length(session_key) = 32),
    account_actor_id uuid NOT NULL,
    character_actor_id uuid NOT NULL,
    started_at_ms bigint CHECK (started_at_ms >= 0),
    ended_at_ms bigint CHECK (ended_at_ms >= 0),
    duration_ms bigint CHECK (duration_ms >= 0),
    client_version text,
    end_reason text CHECK (end_reason IN (
        'LOGOUT', 'DISCONNECTED', 'KICKED', 'HANDOFF', 'SHUTDOWN', 'REPLACED', 'OTHER'
    )),
    PRIMARY KEY (stream_id, session_key),
    CHECK (started_at_ms IS NOT NULL OR ended_at_ms IS NOT NULL),
    CHECK (ended_at_ms >= started_at_ms),
    CHECK ((ended_at_ms IS NULL AND duration_ms IS NULL AND end_reason IS NULL)
        OR (ended_at_ms IS NOT NULL AND duration_ms IS NOT NULL AND end_reason IS NOT NULL))
);
CREATE INDEX fact_session_started ON analytics_internal.fact_session(started_at_ms);
CREATE INDEX fact_session_ended ON analytics_internal.fact_session(ended_at_ms);

CREATE TABLE analytics_internal.fact_death (
    stream_id uuid NOT NULL REFERENCES analytics_internal.spool_checkpoint,
    event_id uuid NOT NULL,
    occurred_at_ms bigint NOT NULL CHECK (occurred_at_ms >= 0),
    character_actor_id uuid NOT NULL,
    level bigint NOT NULL CHECK (level > 0),
    cause text NOT NULL CHECK (cause IN ('CREATURE', 'PLAYER', 'ENVIRONMENT', 'OTHER')),
    PRIMARY KEY (stream_id, event_id)
);
CREATE INDEX fact_death_time ON analytics_internal.fact_death(occurred_at_ms);

CREATE TABLE analytics_internal.fact_level (
    stream_id uuid NOT NULL REFERENCES analytics_internal.spool_checkpoint,
    event_id uuid NOT NULL,
    occurred_at_ms bigint NOT NULL CHECK (occurred_at_ms >= 0),
    character_actor_id uuid NOT NULL,
    previous_level bigint NOT NULL CHECK (previous_level > 0),
    level bigint NOT NULL CHECK (level > 0 AND level <> previous_level),
    PRIMARY KEY (stream_id, event_id)
);
CREATE INDEX fact_level_time ON analytics_internal.fact_level(occurred_at_ms);

REVOKE ALL ON ALL TABLES IN SCHEMA analytics_internal, analytics_private FROM PUBLIC;
GRANT SELECT, INSERT ON analytics_internal.key_epochs, analytics_internal.spool_receipt
    TO oteryn_analytics_writer;
GRANT SELECT, INSERT, UPDATE ON analytics_internal.spool_checkpoint, analytics_internal.fact_session
    TO oteryn_analytics_writer;
GRANT INSERT ON analytics_internal.fact_level,
    analytics_internal.fact_death TO oteryn_analytics_writer;

-- Operational view contains no actor identifiers and can be used before rollups.
CREATE VIEW analytics_rollup.ingestion_progress WITH (security_barrier = true) AS
SELECT world_id, channel_id, node_id, stream_id, sequence, heartbeat_ms, observed_through_ms,
    closed, queue_full, spool_full, publish_failed, invalid, unsupported
FROM analytics_internal.spool_checkpoint;
REVOKE ALL ON analytics_rollup.ingestion_progress FROM PUBLIC;
GRANT SELECT ON analytics_rollup.ingestion_progress TO oteryn_analytics_reader;
