SET LOCAL search_path = pg_catalog;

-- Fact insertion and the receipt share a transaction. The receipt survives
-- raw retention, so an old retry cannot recreate an expired fact.
CREATE TABLE analytics_internal.economy_receipt (
    kind text NOT NULL,
    event_id uuid NOT NULL,
    PRIMARY KEY (kind, event_id)
);

CREATE TABLE analytics_internal.fact_item_flow (
    occurred_at_ms bigint NOT NULL,
    event_id uuid NOT NULL,
    world_id uuid NOT NULL,
    item_key text NOT NULL,
    quantity_delta bigint NOT NULL CHECK (quantity_delta <> 0),
    PRIMARY KEY (occurred_at_ms, event_id)
) PARTITION BY RANGE (occurred_at_ms);
CREATE TABLE analytics_internal.fact_currency_flow (
    occurred_at_ms bigint NOT NULL,
    event_id uuid NOT NULL,
    world_id uuid NOT NULL,
    source text NOT NULL,
    direction text NOT NULL,
    units bigint NOT NULL CHECK (units > 0),
    PRIMARY KEY (occurred_at_ms, event_id)
) PARTITION BY RANGE (occurred_at_ms);
CREATE TABLE analytics_internal.fact_market_trade (
    occurred_at_ms bigint NOT NULL,
    event_id uuid NOT NULL,
    world_id uuid NOT NULL,
    item_key text NOT NULL,
    units bigint NOT NULL CHECK (units > 0),
    unit_price bigint NOT NULL CHECK (unit_price > 0),
    PRIMARY KEY (occurred_at_ms, event_id)
) PARTITION BY RANGE (occurred_at_ms);

-- One-day partitions are created only for facts within ordinary retention.
CREATE FUNCTION analytics_internal.ensure_economy_day(p_world uuid, p_at bigint) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
DECLARE
    day_ms constant bigint := 86400000;
    now_ms bigint := floor(extract(epoch FROM statement_timestamp()) * 1000);
    start_ms bigint := p_at / day_ms * day_ms;
    parent_name text;
    child_name text;
BEGIN
    IF p_at IS NULL OR p_at < 0 OR p_at > now_ms + day_ms OR (
        p_at < now_ms - 400 * day_ms
        AND NOT analytics_private.is_held(p_world, p_at, p_at + 1)
    ) THEN
        RETURN false;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_economy_day'));
    FOREACH parent_name IN ARRAY ARRAY['fact_currency_flow', 'fact_item_flow', 'fact_market_trade'] LOOP
        child_name := parent_name || '_' || (start_ms / day_ms)::text;
        IF to_regclass(format('analytics_internal.%I', child_name)) IS NULL THEN
            EXECUTE format('CREATE TABLE analytics_internal.%I PARTITION OF analytics_internal.%I
                FOR VALUES FROM (%L) TO (%L)', child_name, parent_name, start_ms, start_ms + day_ms);
            EXECUTE format('REVOKE ALL ON TABLE analytics_internal.%I FROM PUBLIC', child_name);
        END IF;
    END LOOP;
    RETURN true;
END
$$;
REVOKE ALL ON FUNCTION analytics_internal.ensure_economy_day(uuid,bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_internal.ensure_economy_day(uuid,bigint) TO oteryn_analytics_writer;
GRANT INSERT ON analytics_internal.economy_receipt, analytics_internal.fact_item_flow,
    analytics_internal.fact_currency_flow, analytics_internal.fact_market_trade TO oteryn_analytics_writer;

CREATE TABLE analytics_internal.economy_dirty (
    world_id uuid NOT NULL,
    day_ms bigint NOT NULL,
    PRIMARY KEY (day_ms, world_id)
);
CREATE TABLE analytics_rollup.economy (
    world_id uuid NOT NULL,
    grain_ms bigint NOT NULL CHECK (grain_ms IN (60000, 3600000, 86400000)),
    bucket_ms bigint NOT NULL,
    kind text NOT NULL CHECK (kind IN ('item', 'currency', 'market')),
    dimension text NOT NULL,
    direction text NOT NULL,
    units numeric NOT NULL,
    trade_gold numeric NOT NULL,
    event_count bigint NOT NULL,
    PRIMARY KEY (world_id, grain_ms, bucket_ms, kind, dimension, direction)
);
CREATE INDEX economy_expiry ON analytics_rollup.economy(grain_ms, bucket_ms);
GRANT SELECT ON analytics_rollup.economy TO oteryn_analytics_reader;

CREATE FUNCTION analytics_internal.economy_dirty_fact() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    INSERT INTO analytics_internal.economy_dirty (world_id, day_ms)
    VALUES (NEW.world_id, NEW.occurred_at_ms / 86400000 * 86400000)
    ON CONFLICT (day_ms, world_id) DO UPDATE SET day_ms = EXCLUDED.day_ms;
    RETURN NULL;
END
$$;
CREATE TRIGGER economy_dirty_currency AFTER INSERT ON analytics_internal.fact_currency_flow
FOR EACH ROW EXECUTE FUNCTION analytics_internal.economy_dirty_fact();
CREATE TRIGGER economy_dirty_item AFTER INSERT ON analytics_internal.fact_item_flow
FOR EACH ROW EXECUTE FUNCTION analytics_internal.economy_dirty_fact();
CREATE TRIGGER economy_dirty_market AFTER INSERT ON analytics_internal.fact_market_trade
FOR EACH ROW EXECUTE FUNCTION analytics_internal.economy_dirty_fact();

CREATE FUNCTION analytics_internal.refresh_economy() RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    job analytics_internal.economy_dirty%ROWTYPE;
    day_end bigint;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_economy_day'));
    SELECT * INTO job FROM analytics_internal.economy_dirty
    ORDER BY day_ms, world_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        RETURN false;
    END IF;
    IF job.day_ms < (floor(extract(epoch FROM now()) / 86400)::bigint - 400) * 86400000 THEN
        DELETE FROM analytics_internal.economy_dirty WHERE world_id = job.world_id AND day_ms = job.day_ms;
        RETURN true;
    END IF;
    day_end := job.day_ms + 86400000;
    DELETE FROM analytics_rollup.economy
    WHERE world_id = job.world_id AND bucket_ms >= job.day_ms AND bucket_ms < day_end;
    INSERT INTO analytics_rollup.economy
    WITH facts(stamp, kind, dimension, direction, units, trade_gold) AS (
        SELECT occurred_at_ms, 'item', item_key, '', quantity_delta, 0::numeric
        FROM analytics_internal.fact_item_flow
        WHERE world_id = job.world_id AND occurred_at_ms >= job.day_ms AND occurred_at_ms < day_end
        UNION ALL
        SELECT occurred_at_ms, 'currency', source, direction, units, 0::numeric
        FROM analytics_internal.fact_currency_flow
        WHERE world_id = job.world_id AND occurred_at_ms >= job.day_ms AND occurred_at_ms < day_end
        UNION ALL
        SELECT occurred_at_ms, 'market', item_key, '', units, units::numeric * unit_price
        FROM analytics_internal.fact_market_trade
        WHERE world_id = job.world_id AND occurred_at_ms >= job.day_ms AND occurred_at_ms < day_end
    )
    SELECT job.world_id, grain, stamp / grain * grain, kind, dimension, direction,
        sum(units), sum(trade_gold), count(*)
    FROM facts CROSS JOIN unnest(ARRAY[60000,3600000,86400000]::bigint[]) AS grains(grain)
    WHERE grain <> 60000 OR stamp >= (floor(extract(epoch FROM now()) / 86400)::bigint - 7) * 86400000
    GROUP BY grain, stamp / grain * grain, kind, dimension, direction;
    DELETE FROM analytics_internal.economy_dirty WHERE day_ms = job.day_ms AND world_id = job.world_id;
    RETURN true;
END
$$;
REVOKE ALL ON FUNCTION analytics_internal.economy_dirty_fact(),
    analytics_internal.refresh_economy() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_internal.refresh_economy() TO oteryn_analytics_writer;
