-- ADM-G8 best-effort telemetry. Raw actor IDs are visible only to the worker.
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'oteryn_game_analytics_spool_reader') THEN
        BEGIN
            CREATE ROLE oteryn_game_analytics_spool_reader NOLOGIN NOINHERIT;
        EXCEPTION WHEN duplicate_object OR unique_violation THEN
            -- Another database on this cluster may provision the same role.
            NULL;
        END;
    END IF;
    IF EXISTS (
        SELECT FROM pg_roles AS r
        WHERE r.rolname = 'oteryn_game_analytics_spool_reader'
          AND (r.rolcanlogin OR r.rolinherit OR r.rolsuper OR r.rolcreaterole
               OR r.rolcreatedb OR r.rolreplication OR r.rolbypassrls
               OR EXISTS (SELECT FROM pg_auth_members WHERE member = r.oid))
    ) THEN
        RAISE EXCEPTION 'unsafe analytics spool reader role';
    END IF;
END
$$;

CREATE SCHEMA game_analytics_spool;
REVOKE ALL ON SCHEMA game_analytics_spool FROM PUBLIC;
GRANT USAGE ON SCHEMA game_analytics_spool
    TO oteryn_game_runtime, oteryn_game_analytics_spool_reader;

CREATE TABLE game_analytics_spool.streams (
    stream_id uuid PRIMARY KEY CHECK (stream_id <> '00000000-0000-0000-0000-000000000000'),
    node_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(node_id)),
    world_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(world_id)),
    channel_id uuid NOT NULL CHECK (public.game_node_is_uuid_v7(channel_id)),
    head bigint NOT NULL DEFAULT 0,
    acknowledged bigint NOT NULL DEFAULT 0,
    queue_full bigint NOT NULL DEFAULT 0 CHECK (queue_full >= 0),
    spool_full bigint NOT NULL DEFAULT 0 CHECK (spool_full >= 0),
    publish_failed bigint NOT NULL DEFAULT 0 CHECK (publish_failed >= 0),
    observed_through_ms bigint CHECK (
        observed_through_ms BETWEEN 0 AND 9007199254740991 AND observed_through_ms % 60000 = 0
    ),
    heartbeat_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    closed boolean NOT NULL DEFAULT false,
    rejected_batch_id uuid,
    rejected_batch_digest bytea,
    CHECK (world_id <> channel_id),
    CHECK (acknowledged >= 0 AND head - acknowledged BETWEEN 0 AND 10000)
);

CREATE TABLE game_analytics_spool.events (
    stream_id uuid NOT NULL REFERENCES game_analytics_spool.streams,
    sequence bigint NOT NULL CHECK (sequence > 0),
    event_id uuid NOT NULL CHECK (event_id <> '00000000-0000-0000-0000-000000000000'),
    envelope jsonb NOT NULL CHECK (jsonb_typeof(envelope) = 'object' AND octet_length(envelope::text) <= 4096),
    PRIMARY KEY (stream_id, sequence),
    UNIQUE (stream_id, event_id)
);

REVOKE ALL ON ALL TABLES IN SCHEMA game_analytics_spool FROM PUBLIC;
GRANT SELECT ON game_analytics_spool.events TO oteryn_game_analytics_spool_reader;
GRANT SELECT (
    stream_id, node_id, world_id, channel_id, head, acknowledged, queue_full,
    spool_full, publish_failed, observed_through_ms, heartbeat_at, closed
) ON game_analytics_spool.streams TO oteryn_game_analytics_spool_reader;

CREATE FUNCTION game_analytics_spool.register(
    p_stream uuid, p_node uuid, p_world uuid, p_channel uuid
) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
BEGIN
    INSERT INTO game_analytics_spool.streams(stream_id, node_id, world_id, channel_id)
    VALUES (p_stream, p_node, p_world, p_channel)
    ON CONFLICT (stream_id) DO NOTHING;

    IF NOT EXISTS (
        SELECT FROM game_analytics_spool.streams
        WHERE stream_id = p_stream AND node_id = p_node AND world_id = p_world
            AND channel_id = p_channel
    ) THEN
        RAISE EXCEPTION 'analytics spool scope conflict' USING ERRCODE = '22023';
    END IF;
END
$$;

-- False reports a capacity rejection. The first event ID identifies a retry
-- of the most recent rejected batch. Persist its count once, even if the
-- caller lost the rejection response or capacity opens before the retry.
CREATE FUNCTION game_analytics_spool.append(
    p_stream uuid,
    p_events jsonb,
    p_queue_full bigint,
    p_publish_failed bigint,
    p_observed_through_ms bigint,
    p_close boolean
) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
DECLARE
    stream game_analytics_spool.streams%ROWTYPE;
    batch_id uuid;
    batch_digest bytea;
    new_count bigint;
    rejected boolean;
BEGIN
    IF jsonb_typeof(p_events) IS DISTINCT FROM 'array'
        OR p_queue_full IS NULL OR p_publish_failed IS NULL OR p_close IS NULL
    THEN
        RAISE EXCEPTION 'invalid analytics spool append' USING ERRCODE = '22023';
    END IF;

    IF jsonb_array_length(p_events) > 1000 OR EXISTS (
        SELECT FROM jsonb_array_elements(p_events) AS e(value)
        WHERE jsonb_typeof(e.value) <> 'object' OR octet_length(e.value::text) > 4096
            OR jsonb_typeof(e.value->'event_id') IS DISTINCT FROM 'string'
    ) OR (
        SELECT count(DISTINCT (e.value->>'event_id')::uuid)
        FROM jsonb_array_elements(p_events) AS e(value)
    ) <> jsonb_array_length(p_events) THEN
        RAISE EXCEPTION 'invalid analytics spool batch' USING ERRCODE = '22023';
    END IF;

    SELECT * INTO STRICT stream FROM game_analytics_spool.streams
    WHERE stream_id = p_stream FOR UPDATE;
    IF stream.closed THEN
        IF p_close AND jsonb_array_length(p_events) = 0
            AND p_queue_full = stream.queue_full AND p_publish_failed = stream.publish_failed
            AND coalesce(p_observed_through_ms, stream.observed_through_ms)
                IS NOT DISTINCT FROM stream.observed_through_ms
        THEN
            RETURN true;
        END IF;
        RAISE EXCEPTION 'analytics spool is closed' USING ERRCODE = '22023';
    END IF;

    IF p_queue_full < stream.queue_full OR p_publish_failed < stream.publish_failed
        OR p_observed_through_ms < stream.observed_through_ms
        OR (p_close AND jsonb_array_length(p_events) <> 0)
    THEN
        RAISE EXCEPTION 'invalid analytics spool progress' USING ERRCODE = '22023';
    END IF;

    IF EXISTS (
        SELECT FROM jsonb_array_elements(p_events) AS e(value)
        JOIN game_analytics_spool.events AS existing
          ON existing.stream_id = p_stream AND existing.event_id = (e.value->>'event_id')::uuid
        WHERE existing.envelope IS DISTINCT FROM e.value
    ) THEN
        RAISE EXCEPTION 'analytics spool event conflict' USING ERRCODE = '22023';
    END IF;

    batch_id := (p_events->0->>'event_id')::uuid;
    batch_digest := sha256(convert_to(p_events::text, 'UTF8'));
    IF batch_id = stream.rejected_batch_id THEN
        IF batch_digest IS DISTINCT FROM stream.rejected_batch_digest THEN
            RAISE EXCEPTION 'analytics spool batch conflict' USING ERRCODE = '22023';
        END IF;
        RETURN false;
    END IF;

    SELECT count(*) INTO new_count
    FROM jsonb_array_elements(p_events) AS e(value)
    WHERE NOT EXISTS (
        SELECT FROM game_analytics_spool.events AS existing
        WHERE existing.stream_id = p_stream AND existing.event_id = (e.value->>'event_id')::uuid
    );
    rejected := stream.head - stream.acknowledged + new_count > 10000;
    IF rejected THEN
        UPDATE game_analytics_spool.streams
        SET spool_full = spool_full + new_count,
            rejected_batch_id = batch_id,
            rejected_batch_digest = batch_digest
        WHERE stream_id = p_stream;
    ELSE
        INSERT INTO game_analytics_spool.events(stream_id, sequence, event_id, envelope)
        SELECT p_stream, stream.head + row_number() OVER (ORDER BY e.ordinal),
            (e.value->>'event_id')::uuid, e.value
        FROM jsonb_array_elements(p_events) WITH ORDINALITY AS e(value, ordinal)
        WHERE NOT EXISTS (
            SELECT FROM game_analytics_spool.events AS existing
            WHERE existing.stream_id = p_stream AND existing.event_id = (e.value->>'event_id')::uuid
        );
    END IF;

    UPDATE game_analytics_spool.streams
    SET head = head + CASE WHEN rejected THEN 0 ELSE new_count END,
        queue_full = p_queue_full,
        publish_failed = p_publish_failed,
        observed_through_ms = coalesce(p_observed_through_ms, observed_through_ms),
        heartbeat_at = clock_timestamp(),
        closed = p_close
    WHERE stream_id = p_stream;
    RETURN NOT rejected;
END
$$;

CREATE FUNCTION game_analytics_spool.acknowledge(p_stream uuid, p_sequence bigint)
RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
DECLARE
    stream game_analytics_spool.streams%ROWTYPE;
BEGIN
    SELECT * INTO STRICT stream FROM game_analytics_spool.streams
    WHERE stream_id = p_stream FOR UPDATE;
    IF p_sequence IS NULL OR p_sequence < 0 OR p_sequence > stream.head THEN
        RAISE EXCEPTION 'invalid analytics spool acknowledgement' USING ERRCODE = '22023';
    END IF;
    IF p_sequence > stream.acknowledged THEN
        DELETE FROM game_analytics_spool.events
        WHERE stream_id = p_stream AND sequence <= p_sequence;
        UPDATE game_analytics_spool.streams SET acknowledged = p_sequence
        WHERE stream_id = p_stream;
    END IF;
END
$$;

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA game_analytics_spool FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_analytics_spool.register(uuid, uuid, uuid, uuid),
    game_analytics_spool.append(uuid, jsonb, bigint, bigint, bigint, boolean)
    TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_analytics_spool.acknowledge(uuid, bigint)
    TO oteryn_game_analytics_spool_reader;
