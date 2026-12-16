SET LOCAL search_path = pg_catalog;

ALTER TABLE analytics_internal.spool_checkpoint ADD COLUMN registered_ms bigint;
CREATE TABLE analytics_internal.activity_dirty (
    world_id uuid NOT NULL,
    day_ms bigint NOT NULL,
    PRIMARY KEY (day_ms, world_id)
);

CREATE TABLE analytics_rollup.activity (
    world_id uuid NOT NULL,
    grain_ms bigint NOT NULL CHECK (grain_ms IN (60000, 3600000, 86400000)),
    bucket_ms bigint NOT NULL,
    online bigint,
    peak bigint NOT NULL,
    dau bigint,
    session_count bigint NOT NULL,
    session_duration_ms numeric(30, 0) NOT NULL,
    length_bins bigint[] NOT NULL CHECK (cardinality(length_bins) = 5),
    PRIMARY KEY (world_id, grain_ms, bucket_ms)
);
CREATE INDEX activity_expiry ON analytics_rollup.activity(grain_ms, bucket_ms);
GRANT SELECT ON analytics_rollup.activity TO oteryn_analytics_reader;

-- The collection window is explicit per producer. Old checkpoints installed
-- before this migration have an unknown start until their next Game read.
CREATE FUNCTION analytics_internal.activity_dirty_range(p_world uuid, p_first bigint, p_last bigint)
RETURNS void LANGUAGE sql SET search_path = pg_catalog AS $$
    INSERT INTO analytics_internal.activity_dirty (world_id, day_ms)
    SELECT p_world, day_start
    FROM generate_series(
        greatest(p_first / 86400000 * 86400000,
            (floor(extract(epoch FROM now()) / 86400)::bigint - 90) * 86400000),
        least(p_last / 86400000 * 86400000,
            floor(extract(epoch FROM now()) / 86400)::bigint * 86400000),
        86400000::bigint
    ) AS days(day_start)
    WHERE p_first IS NOT NULL AND p_last IS NOT NULL
    ORDER BY day_start
    ON CONFLICT (day_ms, world_id) DO UPDATE SET day_ms = EXCLUDED.day_ms;
$$;

CREATE FUNCTION analytics_internal.activity_dirty_session() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    scope analytics_internal.spool_checkpoint%ROWTYPE;
BEGIN
    SELECT * INTO STRICT scope FROM analytics_internal.spool_checkpoint WHERE stream_id = NEW.stream_id;
    PERFORM analytics_internal.activity_dirty_range(scope.world_id,
        coalesce(NEW.started_at_ms, NEW.ended_at_ms),
        coalesce(NEW.ended_at_ms, greatest(scope.observed_through_ms, NEW.started_at_ms)));
    RETURN NULL;
END
$$;

CREATE FUNCTION analytics_internal.activity_dirty_frontier() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.observed_through_ms > OLD.observed_through_ms
        OR (NEW.observed_through_ms IS NOT NULL AND OLD.observed_through_ms IS NULL)
        OR NEW.registered_ms IS DISTINCT FROM OLD.registered_ms
    THEN
        PERFORM analytics_internal.activity_dirty_range(NEW.world_id,
            coalesce(OLD.observed_through_ms, NEW.registered_ms),
            NEW.observed_through_ms);
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER activity_dirty_session AFTER INSERT OR UPDATE ON analytics_internal.fact_session
FOR EACH ROW EXECUTE FUNCTION analytics_internal.activity_dirty_session();
CREATE TRIGGER activity_dirty_frontier AFTER UPDATE ON analytics_internal.spool_checkpoint
FOR EACH ROW EXECUTE FUNCTION analytics_internal.activity_dirty_frontier();

-- One world-UTC day per call. Keep the dirty row locked through materialization
-- so concurrent ingestion cannot lose a late correction.
CREATE FUNCTION analytics_internal.refresh_activity() RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    job analytics_internal.activity_dirty%ROWTYPE;
    day_end bigint;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_telemetry_day'));
    SELECT * INTO job FROM analytics_internal.activity_dirty
    ORDER BY day_ms, world_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        RETURN false;
    END IF;
    IF job.day_ms < (floor(extract(epoch FROM now()) / 86400)::bigint - 90) * 86400000 THEN
        DELETE FROM analytics_internal.activity_dirty WHERE world_id = job.world_id AND day_ms = job.day_ms;
        RETURN true;
    END IF;
    day_end := job.day_ms + 86400000;

    DELETE FROM analytics_rollup.activity
        WHERE world_id = job.world_id AND bucket_ms >= job.day_ms AND bucket_ms < day_end;
    INSERT INTO analytics_rollup.activity
    WITH coverage AS MATERIALIZED (
        SELECT stream_id, registered_ms, observed_through_ms AS through_ms
        FROM analytics_internal.spool_checkpoint
        WHERE world_id = job.world_id AND registered_ms < day_end
            AND observed_through_ms > job.day_ms
    ),
    buckets AS MATERIALIZED (
        SELECT grain, tick
        FROM unnest(ARRAY[60000,3600000,86400000]::bigint[]) AS grains(grain)
        CROSS JOIN LATERAL generate_series(job.day_ms, day_end-grain, grain) AS ticks(tick)
        WHERE EXISTS (
            SELECT FROM coverage
            WHERE registered_ms < tick + grain AND through_ms >= tick + grain
        )
    ),
    spans AS MATERIALIZED (
        SELECT s.account_actor_id, greatest(s.started_at_ms, c.registered_ms, job.day_ms) AS begins,
            least(coalesce(s.ended_at_ms, c.through_ms), c.through_ms, day_end) AS ends
        FROM coverage c
        JOIN analytics_internal.fact_session s USING (stream_id)
        WHERE s.started_at_ms < least(c.through_ms, day_end)
            AND coalesce(s.ended_at_ms, c.through_ms) > greatest(c.registered_ms, job.day_ms)
    ),
    points AS (
        SELECT begins AS stamp, 1 AS delta FROM spans WHERE begins < ends
        UNION ALL SELECT ends, -1 FROM spans WHERE begins < ends
        UNION ALL SELECT tick, 0 FROM buckets
    ),
    online AS (
        SELECT stamp, sum(sum(delta)) OVER (ORDER BY stamp)::bigint AS count
        FROM points GROUP BY stamp
    ),
    concurrency AS (
        SELECT g.grain, stamp / g.grain * g.grain AS tick, max(count) AS peak,
            coalesce(max(count) FILTER (WHERE stamp % g.grain = 0), 0) AS online
        FROM online CROSS JOIN unnest(ARRAY[60000,3600000,86400000]::bigint[]) AS g(grain)
        GROUP BY g.grain, stamp / g.grain * g.grain
    ),
    lengths AS (
        SELECT g.grain, s.ended_at_ms / g.grain * g.grain AS tick,
            count(*) AS session_count, sum(s.duration_ms) AS session_duration_ms,
            ARRAY[
                count(*) FILTER (WHERE s.duration_ms < 60000),
                count(*) FILTER (WHERE s.duration_ms >= 60000 AND s.duration_ms < 300000),
                count(*) FILTER (WHERE s.duration_ms >= 300000 AND s.duration_ms < 1800000),
                count(*) FILTER (WHERE s.duration_ms >= 1800000 AND s.duration_ms < 3600000),
                count(*) FILTER (WHERE s.duration_ms >= 3600000)
            ] AS bins
        FROM analytics_internal.fact_session s JOIN coverage c USING (stream_id)
        CROSS JOIN unnest(ARRAY[60000,3600000,86400000]::bigint[]) AS g(grain)
        WHERE s.started_at_ms IS NOT NULL AND s.ended_at_ms >= greatest(job.day_ms, c.registered_ms)
            AND s.ended_at_ms < least(day_end, c.through_ms)
        GROUP BY g.grain, s.ended_at_ms / g.grain * g.grain
    )
    SELECT job.world_id, b.grain, b.tick,
        CASE WHEN EXISTS (SELECT FROM coverage WHERE registered_ms <= b.tick AND through_ms > b.tick)
             THEN coalesce(o.online,0) END,
        coalesce(o.peak,0),
        CASE WHEN b.grain = 86400000 THEN
            (SELECT count(DISTINCT account_actor_id) FROM spans WHERE begins < ends)
        END,
        coalesce(l.session_count,0), coalesce(l.session_duration_ms,0),
        coalesce(l.bins, ARRAY[0,0,0,0,0]::bigint[])
    FROM buckets b LEFT JOIN concurrency o USING (grain,tick) LEFT JOIN lengths l USING(grain,tick)
    WHERE b.grain <> 60000 OR b.tick >= (floor(extract(epoch FROM now()) / 86400)::bigint - 7) * 86400000;
    DELETE FROM analytics_internal.activity_dirty WHERE world_id = job.world_id AND day_ms = job.day_ms;
    RETURN true;
END
$$;

REVOKE ALL ON FUNCTION analytics_internal.activity_dirty_range(uuid,bigint,bigint),
    analytics_internal.activity_dirty_session(), analytics_internal.activity_dirty_frontier(),
    analytics_internal.refresh_activity() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_internal.refresh_activity() TO oteryn_analytics_writer;

-- Queue loss is assigned to the heartbeat that first made a cumulative
-- counter visible. This is discovery time, not a guessed loss timestamp.
CREATE TABLE analytics_rollup.queue_drops (
    world_id uuid NOT NULL,
    grain_ms bigint NOT NULL CHECK (grain_ms IN (60000, 3600000, 86400000)),
    bucket_ms bigint NOT NULL,
    queue_full numeric NOT NULL,
    spool_full numeric NOT NULL,
    publish_failed numeric NOT NULL,
    PRIMARY KEY (world_id, grain_ms, bucket_ms)
);
CREATE INDEX queue_drops_expiry ON analytics_rollup.queue_drops(grain_ms, bucket_ms);
GRANT SELECT ON analytics_rollup.queue_drops TO oteryn_analytics_reader;

CREATE FUNCTION analytics_internal.rollup_queue_drops() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.heartbeat_ms IS NULL OR (
        NEW.heartbeat_ms IS NOT DISTINCT FROM OLD.heartbeat_ms
        AND NEW.queue_full = OLD.queue_full
        AND NEW.spool_full = OLD.spool_full
        AND NEW.publish_failed = OLD.publish_failed
    ) THEN
        RETURN NULL;
    END IF;
    INSERT INTO analytics_rollup.queue_drops AS totals
        (world_id, grain_ms, bucket_ms, queue_full, spool_full, publish_failed)
    SELECT NEW.world_id, grain, NEW.heartbeat_ms / grain * grain,
        NEW.queue_full - OLD.queue_full, NEW.spool_full - OLD.spool_full,
        NEW.publish_failed - OLD.publish_failed
    FROM unnest(ARRAY[60000, 3600000, 86400000]::bigint[]) AS grains(grain)
    WHERE (grain <> 60000 OR NEW.heartbeat_ms >= (floor(extract(epoch FROM now()) / 86400)::bigint - 7) * 86400000)
      AND (grain <> 3600000 OR NEW.heartbeat_ms >= (floor(extract(epoch FROM now()) / 86400)::bigint - 400) * 86400000)
    ORDER BY grain
    ON CONFLICT (world_id, grain_ms, bucket_ms) DO UPDATE
    SET queue_full = totals.queue_full + EXCLUDED.queue_full,
        spool_full = totals.spool_full + EXCLUDED.spool_full,
        publish_failed = totals.publish_failed + EXCLUDED.publish_failed;
    RETURN NULL;
END
$$;
CREATE TRIGGER activity_queue_drops AFTER UPDATE ON analytics_internal.spool_checkpoint
FOR EACH ROW EXECUTE FUNCTION analytics_internal.rollup_queue_drops();
REVOKE ALL ON FUNCTION analytics_internal.rollup_queue_drops() FROM PUBLIC;
