SET LOCAL search_path = pg_catalog;

-- Provisioning owners record holds over a World and a half-open event-time
-- interval. Both actor and release evidence survive the held facts.
CREATE TABLE analytics_private.legal_hold (
    hold_id uuid PRIMARY KEY DEFAULT uuidv7(),
    world_id uuid NOT NULL,
    from_ms bigint NOT NULL CHECK (from_ms >= 0),
    to_ms bigint NOT NULL CHECK (to_ms > from_ms),
    reason text NOT NULL CHECK (length(reason) BETWEEN 1 AND 512),
    placed_by text NOT NULL CHECK (length(placed_by) BETWEEN 1 AND 128),
    placed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    released_by text CHECK (length(released_by) BETWEEN 1 AND 128),
    released_at timestamptz CHECK (released_at >= placed_at),
    CHECK ((released_at IS NULL) = (released_by IS NULL))
);
CREATE INDEX analytics_hold_world ON analytics_private.legal_hold(world_id, from_ms, to_ms)
    WHERE released_at IS NULL;
REVOKE ALL ON analytics_private.legal_hold FROM PUBLIC;

CREATE FUNCTION analytics_private.guard_hold() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_retention'));
    IF TG_OP IN ('DELETE', 'TRUNCATE') OR (TG_OP = 'UPDATE' AND (
        OLD.released_at IS NOT NULL OR NEW.released_at IS NULL
        OR (OLD.hold_id, OLD.world_id, OLD.from_ms, OLD.to_ms, OLD.reason, OLD.placed_by, OLD.placed_at)
          IS DISTINCT FROM
           (NEW.hold_id, NEW.world_id, NEW.from_ms, NEW.to_ms, NEW.reason, NEW.placed_by, NEW.placed_at)
    )) THEN
        RAISE EXCEPTION 'only release of an existing analytics hold is allowed' USING ERRCODE = '22023';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER analytics_hold_guard BEFORE INSERT OR UPDATE OR DELETE ON analytics_private.legal_hold
FOR EACH ROW EXECUTE FUNCTION analytics_private.guard_hold();
CREATE TRIGGER analytics_hold_truncate BEFORE TRUNCATE ON analytics_private.legal_hold
FOR EACH STATEMENT EXECUTE FUNCTION analytics_private.guard_hold();

CREATE FUNCTION analytics_private.is_held(p_world uuid, p_start bigint, p_end bigint)
RETURNS boolean LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT FROM analytics_private.legal_hold
        WHERE world_id = p_world AND released_at IS NULL
          AND from_ms < p_end AND to_ms > p_start
    )
$$;

ALTER TABLE analytics_private.identity_map ADD COLUMN last_seen timestamptz NOT NULL DEFAULT now();
CREATE INDEX identity_map_retention ON analytics_private.identity_map(last_seen);
CREATE OR REPLACE FUNCTION analytics_private.issue_actor(
    p_epoch bigint, p_kind text, p_binding bytea, p_operational_id uuid
) RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog
AS $$
DECLARE
    actor_id uuid;
BEGIN
    INSERT INTO analytics_private.identity_map AS m (epoch, actor_kind, binding, operational_id)
    VALUES (p_epoch, p_kind, p_binding, p_operational_id)
    ON CONFLICT (epoch, actor_kind, binding) DO UPDATE SET last_seen = greatest(m.last_seen, now())
    WHERE m.operational_id = EXCLUDED.operational_id
    RETURNING analytics_actor_id INTO STRICT actor_id;
    RETURN actor_id;
END
$$;

CREATE TABLE analytics_internal.retention_schedule (
    singleton boolean PRIMARY KEY CHECK (singleton),
    next_at timestamptz NOT NULL
);
INSERT INTO analytics_internal.retention_schedule VALUES (true, now());

CREATE FUNCTION analytics_internal.run_retention() RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    day_ms constant bigint := 86400000;
    today bigint := floor(extract(epoch FROM now()) / 86400)::bigint * day_ms;
    activity_cut bigint := today - 90 * day_ms;
    economy_cut bigint := today - 400 * day_ms;
    table_name text;
    old_partition record;
    is_empty boolean;
    removed bigint;
    backlog boolean := false;
BEGIN
    PERFORM 1 FROM analytics_internal.retention_schedule
    WHERE singleton AND next_at <= now() FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        RETURN;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_retention'));
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_economy_day'));
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_telemetry_day'));

    FOREACH table_name IN ARRAY ARRAY['fact_death', 'fact_level'] LOOP
        EXECUTE format('DELETE FROM analytics_internal.%1$I f USING
            (SELECT t.tableoid, t.ctid FROM analytics_internal.%1$I t
             JOIN analytics_internal.spool_checkpoint c USING (stream_id)
             WHERE t.occurred_at_ms < $1
               AND NOT analytics_private.is_held(c.world_id, t.occurred_at_ms, t.occurred_at_ms + 1)
             ORDER BY t.occurred_at_ms LIMIT 1000) old
            WHERE (f.tableoid, f.ctid) = (old.tableoid, old.ctid)', table_name)
        USING activity_cut;
        GET DIAGNOSTICS removed = ROW_COUNT;
        backlog := backlog OR removed = 1000;
    END LOOP;
    FOREACH table_name IN ARRAY ARRAY['fact_currency_flow', 'fact_item_flow', 'fact_market_trade'] LOOP
        EXECUTE format('DELETE FROM analytics_internal.%1$I f USING
            (SELECT t.tableoid, t.ctid FROM analytics_internal.%1$I t
             WHERE t.occurred_at_ms < $1
               AND NOT analytics_private.is_held(t.world_id, t.occurred_at_ms, t.occurred_at_ms + 1)
             ORDER BY t.occurred_at_ms LIMIT 1000) old
            WHERE (f.tableoid, f.ctid) = (old.tableoid, old.ctid)', table_name)
        USING economy_cut;
        GET DIAGNOSTICS removed = ROW_COUNT;
        backlog := backlog OR removed = 1000;
    END LOOP;

    WITH doomed AS (
        SELECT s.first_day_ms, s.stream_id, s.session_key
        FROM analytics_internal.fact_session s JOIN analytics_internal.spool_checkpoint c USING (stream_id)
        WHERE s.first_day_ms < activity_cut
            AND coalesce(s.ended_at_ms, greatest(s.started_at_ms, c.observed_through_ms)) < activity_cut
            AND NOT analytics_private.is_held(c.world_id,
                coalesce(s.started_at_ms, s.ended_at_ms),
                coalesce(s.ended_at_ms, greatest(s.started_at_ms, c.observed_through_ms)) + 1)
        ORDER BY s.first_day_ms, s.stream_id, s.session_key LIMIT 1000
    ), deleted AS (
        DELETE FROM analytics_internal.fact_session s USING doomed d
        WHERE (s.first_day_ms, s.stream_id, s.session_key) = (d.first_day_ms, d.stream_id, d.session_key)
        RETURNING s.stream_id, s.session_key
    )
    DELETE FROM analytics_internal.fact_session_key k USING deleted d
    WHERE (k.stream_id, k.session_key) = (d.stream_id, d.session_key);
    GET DIAGNOSTICS removed = ROW_COUNT;
    backlog := backlog OR removed = 1000;

    FOREACH table_name IN ARRAY ARRAY['activity', 'economy', 'queue_drops'] LOOP
        EXECUTE format('DELETE FROM analytics_rollup.%1$I f USING
            (SELECT ctid FROM analytics_rollup.%1$I t
             WHERE ((grain_ms = 60000 AND bucket_ms < $1) OR (grain_ms = 3600000 AND bucket_ms < $2))
               AND NOT analytics_private.is_held(world_id, bucket_ms, bucket_ms + grain_ms)
             ORDER BY grain_ms, bucket_ms LIMIT 1000) old WHERE f.ctid = old.ctid', table_name)
        USING today - 7 * day_ms, economy_cut;
        GET DIAGNOSTICS removed = ROW_COUNT;
        backlog := backlog OR removed = 1000;
    END LOOP;
    -- Daily aggregate rows contain no actors. The protected map survives only
    -- while a retained, including held, pseudonymous fact still needs it.
    DELETE FROM analytics_private.identity_map m USING (
        SELECT identity.analytics_actor_id FROM analytics_private.identity_map identity
        WHERE identity.last_seen < now() - interval '90 days'
          AND NOT EXISTS (SELECT FROM analytics_internal.fact_session s WHERE s.account_actor_id = identity.analytics_actor_id)
          AND NOT EXISTS (SELECT FROM analytics_internal.fact_session s WHERE s.character_actor_id = identity.analytics_actor_id)
          AND NOT EXISTS (SELECT FROM analytics_internal.fact_death d WHERE d.character_actor_id = identity.analytics_actor_id)
          AND NOT EXISTS (SELECT FROM analytics_internal.fact_level l WHERE l.character_actor_id = identity.analytics_actor_id)
        ORDER BY identity.last_seen LIMIT 1000 FOR UPDATE SKIP LOCKED
    ) expired WHERE m.analytics_actor_id = expired.analytics_actor_id;
    GET DIAGNOSTICS removed = ROW_COUNT;
    backlog := backlog OR removed = 1000;

    IF NOT backlog THEN
        FOR old_partition IN
            SELECT child.relname
            FROM pg_inherits i JOIN pg_class child ON child.oid = i.inhrelid
            JOIN pg_class parent ON parent.oid = i.inhparent
            JOIN pg_namespace n ON n.oid = parent.relnamespace
            WHERE n.nspname = 'analytics_internal'
                AND parent.relname IN ('fact_session', 'fact_death', 'fact_level',
                    'fact_currency_flow', 'fact_item_flow', 'fact_market_trade')
                AND substring(child.relname FROM '_([0-9]+)$')::bigint <
                    CASE WHEN parent.relname IN ('fact_session', 'fact_death', 'fact_level')
                    THEN activity_cut / day_ms ELSE economy_cut / day_ms END
        LOOP
            EXECUTE format('SELECT NOT EXISTS (SELECT FROM analytics_internal.%I)', old_partition.relname)
                INTO is_empty;
            IF is_empty THEN
                EXECUTE format('DROP TABLE analytics_internal.%I', old_partition.relname);
            END IF;
        END LOOP;
    END IF;
    UPDATE analytics_internal.retention_schedule
    SET next_at = now() + CASE WHEN backlog THEN interval '0 seconds' ELSE interval '1 minute' END
    WHERE singleton;
END
$$;

REVOKE ALL ON FUNCTION analytics_private.guard_hold(),
    analytics_private.is_held(uuid,bigint,bigint), analytics_internal.run_retention() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_internal.run_retention() TO oteryn_analytics_writer;
