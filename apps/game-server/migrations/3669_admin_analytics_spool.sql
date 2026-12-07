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
    registered_at timestamptz NOT NULL DEFAULT clock_timestamp(),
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
    spool_full, publish_failed, observed_through_ms, heartbeat_at, registered_at, closed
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

-- Durable analytics projection. The existing ANL audit outboxes keep their
-- original purposes. Only non-identity value fields cross this boundary.
CREATE TABLE game_analytics_spool.economy_capture (
    singleton boolean PRIMARY KEY CHECK (singleton),
    enabled_from timestamptz
);
INSERT INTO game_analytics_spool.economy_capture VALUES (true, NULL);
GRANT SELECT ON game_analytics_spool.economy_capture TO oteryn_game_control;
GRANT UPDATE (enabled_from) ON game_analytics_spool.economy_capture TO oteryn_game_control;
GRANT USAGE ON SCHEMA game_analytics_spool TO oteryn_game_control;

CREATE TABLE game_analytics_spool.economy_events (
    sequence bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    event_id uuid NOT NULL DEFAULT uuidv7(),
    kind text NOT NULL CHECK (kind IN ('item', 'currency', 'market')),
    world_id uuid NOT NULL,
    occurred_at_ms bigint NOT NULL CHECK (occurred_at_ms >= 0),
    item_key text,
    units bigint NOT NULL CHECK (units <> 0),
    unit_price bigint,
    source text,
    direction text,
    UNIQUE (kind, event_id),
    CHECK (CASE kind
        WHEN 'item' THEN item_key IS NOT NULL AND num_nonnulls(unit_price, source, direction) = 0
        WHEN 'market' THEN item_key IS NOT NULL AND units > 0 AND unit_price IS NOT NULL
            AND unit_price > 0 AND num_nonnulls(source, direction) = 0
        WHEN 'currency' THEN item_key IS NULL AND unit_price IS NULL AND units > 0
            AND source IS NOT NULL AND direction IS NOT NULL
    END)
);
REVOKE ALL ON game_analytics_spool.economy_capture, game_analytics_spool.economy_events FROM PUBLIC;
GRANT SELECT ON game_analytics_spool.economy_events TO oteryn_game_analytics_spool_reader;

CREATE FUNCTION game_analytics_spool.capture_item_delta() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
DECLARE
    stamp bigint := floor(extract(epoch FROM clock_timestamp()) * 1000);
    old_units bigint := 0;
    new_units bigint := 0;
    old_key text;
    new_key text;
    old_world uuid;
    new_world uuid;
BEGIN
    IF NOT EXISTS (SELECT FROM game_analytics_spool.economy_capture WHERE enabled_from <= clock_timestamp()) THEN
        RETURN NULL;
    END IF;
    IF TG_OP <> 'INSERT' THEN
        old_world := OLD.world_id;
        IF TG_TABLE_NAME = 'game_item_instances' THEN
            old_key := OLD.definition_production_key;
            old_units := CASE WHEN OLD.lifecycle = 1 THEN OLD.quantity ELSE 0 END;
        ELSE
            old_key := OLD.definition_key;
            old_units := OLD.quantity;
        END IF;
    END IF;
    IF TG_OP <> 'DELETE' THEN
        new_world := NEW.world_id;
        IF TG_TABLE_NAME = 'game_item_instances' THEN
            new_key := NEW.definition_production_key;
            new_units := CASE WHEN NEW.lifecycle = 1 THEN NEW.quantity ELSE 0 END;
        ELSE
            new_key := NEW.definition_key;
            new_units := NEW.quantity;
        END IF;
    END IF;
    IF old_world = new_world AND old_key = new_key THEN
        new_units := new_units - old_units;
        old_units := 0;
    END IF;
    INSERT INTO game_analytics_spool.economy_events (kind, world_id, occurred_at_ms, item_key, units)
    SELECT 'item', delta.world_id, stamp, delta.item_key, delta.units
    FROM (VALUES (old_world, old_key, -old_units), (new_world, new_key, new_units))
        AS delta(world_id, item_key, units)
    WHERE delta.units <> 0;
    RETURN NULL;
END
$$;
CREATE TRIGGER adm_analytics_item_delta
AFTER INSERT OR UPDATE OR DELETE ON public.game_item_instances
FOR EACH ROW EXECUTE FUNCTION game_analytics_spool.capture_item_delta();
CREATE TRIGGER adm_analytics_stash_delta
AFTER INSERT OR UPDATE OR DELETE ON public.game_character_stash_balances
FOR EACH ROW EXECUTE FUNCTION game_analytics_spool.capture_item_delta();

CREATE FUNCTION game_analytics_spool.capture_currency() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
BEGIN
    INSERT INTO game_analytics_spool.economy_events (kind, world_id, occurred_at_ms, source, direction, units)
    SELECT 'currency', NEW.world_id, floor(extract(epoch FROM NEW.occurred_at) * 1000),
        NEW.source, NEW.direction, NEW.total_gold_units
    WHERE EXISTS (SELECT FROM game_analytics_spool.economy_capture WHERE enabled_from <= clock_timestamp());
    RETURN NULL;
END
$$;
CREATE TRIGGER adm_analytics_currency
AFTER INSERT ON public.game_gold_movements
FOR EACH ROW EXECUTE FUNCTION game_analytics_spool.capture_currency();

CREATE FUNCTION game_analytics_spool.capture_market() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
BEGIN
    INSERT INTO game_analytics_spool.economy_events
        (kind, event_id, world_id, occurred_at_ms, item_key, units, unit_price)
    SELECT 'market', s.transaction_id, s.world_id, NEW.occurred_at_us / 1000,
        o.definition_key, NEW.amount, NEW.price
    FROM public.game_market_settlements s
    JOIN public.game_market_offers o ON o.offer_id = NEW.offer_id AND o.world_id = s.world_id
    WHERE s.transaction_id = NEW.transaction_id AND s.kind IN (2, 5)
      AND EXISTS (SELECT FROM game_analytics_spool.economy_capture WHERE enabled_from <= clock_timestamp())
    ON CONFLICT (kind, event_id) DO NOTHING;
    RETURN NULL;
END
$$;
CREATE TRIGGER adm_analytics_market
AFTER INSERT ON public.game_market_history
FOR EACH ROW EXECUTE FUNCTION game_analytics_spool.capture_market();

-- A sequence may be allocated by a slower transaction than its successor.
-- Acknowledge only concrete IDs seen and committed by the analytics worker.
CREATE FUNCTION game_analytics_spool.acknowledge_economy(p_sequences bigint[]) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
BEGIN
    IF p_sequences IS NULL OR cardinality(p_sequences) > 1000 THEN
        RAISE EXCEPTION 'invalid economy acknowledgement' USING ERRCODE = '22023';
    END IF;
    DELETE FROM game_analytics_spool.economy_events WHERE sequence = ANY(p_sequences);
END
$$;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA game_analytics_spool FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_analytics_spool.acknowledge_economy(bigint[])
    TO oteryn_game_analytics_spool_reader;
