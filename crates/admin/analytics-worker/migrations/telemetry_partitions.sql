SET LOCAL search_path = pg_catalog;

-- Preserve any facts ingested by the foundation-only worker during upgrade.
ALTER TABLE analytics_internal.fact_session RENAME TO fact_session_previous;
ALTER TABLE analytics_internal.fact_death RENAME TO fact_death_previous;
ALTER TABLE analytics_internal.fact_level RENAME TO fact_level_previous;

CREATE TABLE analytics_internal.fact_session (
    LIKE analytics_internal.fact_session_previous INCLUDING CONSTRAINTS,
    first_day_ms bigint NOT NULL,
    PRIMARY KEY (first_day_ms, stream_id, session_key),
    FOREIGN KEY (stream_id) REFERENCES analytics_internal.spool_checkpoint
) PARTITION BY RANGE (first_day_ms);
CREATE TABLE analytics_internal.fact_death (
    LIKE analytics_internal.fact_death_previous INCLUDING CONSTRAINTS,
    PRIMARY KEY (occurred_at_ms, stream_id, event_id),
    FOREIGN KEY (stream_id) REFERENCES analytics_internal.spool_checkpoint
) PARTITION BY RANGE (occurred_at_ms);
CREATE TABLE analytics_internal.fact_level (
    LIKE analytics_internal.fact_level_previous INCLUDING CONSTRAINTS,
    PRIMARY KEY (occurred_at_ms, stream_id, event_id),
    FOREIGN KEY (stream_id) REFERENCES analytics_internal.spool_checkpoint
) PARTITION BY RANGE (occurred_at_ms);

-- A session generation retains the partition assigned by its first endpoint.
CREATE TABLE analytics_internal.fact_session_key (
    stream_id uuid NOT NULL REFERENCES analytics_internal.spool_checkpoint,
    session_key bytea NOT NULL CHECK (octet_length(session_key) = 32),
    first_day_ms bigint NOT NULL,
    PRIMARY KEY (stream_id, session_key)
);
CREATE INDEX fact_session_key_day ON analytics_internal.fact_session_key(first_day_ms);
CREATE INDEX fact_session_stream_start ON analytics_internal.fact_session(stream_id, started_at_ms);
CREATE INDEX fact_session_stream_end ON analytics_internal.fact_session(stream_id, ended_at_ms);
CREATE INDEX fact_session_account_actor ON analytics_internal.fact_session(account_actor_id);
CREATE INDEX fact_session_character_actor ON analytics_internal.fact_session(character_actor_id);
CREATE INDEX fact_death_character_actor ON analytics_internal.fact_death(character_actor_id);
CREATE INDEX fact_level_character_actor ON analytics_internal.fact_level(character_actor_id);

-- Internal DDL called by the upgrade and by the time-bounded ingest function.
CREATE FUNCTION analytics_internal.make_telemetry_day(p_day bigint)
RETURNS void LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    parent_name text;
    child_name text;
BEGIN
    FOREACH parent_name IN ARRAY ARRAY['fact_death', 'fact_level', 'fact_session'] LOOP
        child_name := parent_name || '_' || (p_day / 86400000)::text;
        IF to_regclass(format('analytics_internal.%I', child_name)) IS NULL THEN
            EXECUTE format('CREATE TABLE analytics_internal.%I PARTITION OF analytics_internal.%I
                FOR VALUES FROM (%L) TO (%L)', child_name, parent_name, p_day, p_day + 86400000);
            EXECUTE format('REVOKE ALL ON TABLE analytics_internal.%I FROM PUBLIC', child_name);
        END IF;
    END LOOP;
END
$$;
DO $$
DECLARE
    partition_day bigint;
BEGIN
    FOR partition_day IN
        SELECT coalesce(started_at_ms, ended_at_ms) / 86400000 * 86400000 FROM analytics_internal.fact_session_previous
        UNION SELECT occurred_at_ms / 86400000 * 86400000 FROM analytics_internal.fact_death_previous
        UNION SELECT occurred_at_ms / 86400000 * 86400000 FROM analytics_internal.fact_level_previous
    LOOP
        PERFORM analytics_internal.make_telemetry_day(partition_day);
    END LOOP;
END
$$;
INSERT INTO analytics_internal.fact_session
SELECT s.*, coalesce(started_at_ms, ended_at_ms) / 86400000 * 86400000
FROM analytics_internal.fact_session_previous s;
INSERT INTO analytics_internal.fact_session_key
SELECT stream_id, session_key, first_day_ms FROM analytics_internal.fact_session;
INSERT INTO analytics_internal.fact_death SELECT * FROM analytics_internal.fact_death_previous;
INSERT INTO analytics_internal.fact_level SELECT * FROM analytics_internal.fact_level_previous;
DROP TABLE analytics_internal.fact_session_previous, analytics_internal.fact_death_previous,
    analytics_internal.fact_level_previous;

CREATE FUNCTION analytics_internal.ensure_telemetry_day(p_stream uuid, p_at bigint) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    start_ms bigint := p_at / 86400000 * 86400000;
    today bigint := floor(extract(epoch FROM now()) / 86400)::bigint * 86400000;
BEGIN
    IF p_at IS NULL OR p_at < 0 OR start_ms > today + 86400000
        OR (start_ms < today - 90 * 86400000::bigint AND NOT EXISTS (
            SELECT FROM analytics_internal.spool_checkpoint c WHERE c.stream_id = p_stream
                AND analytics_private.is_held(c.world_id, p_at, p_at + 1)
        ))
    THEN
        RETURN false;
    END IF;
    -- Serialize partition DDL across batches, including retention cleanup.
    PERFORM pg_advisory_xact_lock(hashtext('oteryn_analytics_telemetry_day'));
    PERFORM analytics_internal.make_telemetry_day(start_ms);
    RETURN true;
END
$$;
REVOKE ALL ON FUNCTION analytics_internal.ensure_telemetry_day(uuid,bigint),
    analytics_internal.make_telemetry_day(bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_internal.ensure_telemetry_day(uuid,bigint) TO oteryn_analytics_writer;
GRANT SELECT, INSERT ON analytics_internal.fact_session_key TO oteryn_analytics_writer;
GRANT SELECT, INSERT, UPDATE ON analytics_internal.fact_session TO oteryn_analytics_writer;
GRANT INSERT ON analytics_internal.fact_death, analytics_internal.fact_level TO oteryn_analytics_writer;
