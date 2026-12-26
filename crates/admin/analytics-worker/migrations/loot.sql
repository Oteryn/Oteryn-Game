SET LOCAL search_path = pg_catalog;

-- Kills and dropped loot per World, UTC day and content key. The events are counts of a minute
-- without an actor, so the day sums are all that is kept of them. As every daily rollup they have
-- no expiry; their size is bounded by the content keys, not by the players.
CREATE TABLE analytics_rollup.creature_kills (
    world_id uuid NOT NULL,
    day_ms bigint NOT NULL CHECK (day_ms % 86400000 = 0),
    creature_key text NOT NULL CHECK (octet_length(creature_key) BETWEEN 1 AND 128),
    kills numeric(30, 0) NOT NULL CHECK (kills > 0),
    PRIMARY KEY (world_id, day_ms, creature_key)
);
CREATE TABLE analytics_rollup.loot_drops (
    world_id uuid NOT NULL,
    day_ms bigint NOT NULL CHECK (day_ms % 86400000 = 0),
    creature_key text NOT NULL CHECK (octet_length(creature_key) BETWEEN 1 AND 128),
    item_key text NOT NULL CHECK (octet_length(item_key) BETWEEN 1 AND 128),
    units numeric(30, 0) NOT NULL CHECK (units > 0),
    PRIMARY KEY (world_id, day_ms, creature_key, item_key)
);
CREATE INDEX loot_drops_item ON analytics_rollup.loot_drops(world_id, item_key, day_ms);
REVOKE ALL ON analytics_rollup.creature_kills, analytics_rollup.loot_drops FROM PUBLIC;
GRANT SELECT ON analytics_rollup.creature_kills, analytics_rollup.loot_drops
    TO oteryn_analytics_reader;

-- The caller has inserted the receipt of the event in this transaction, so a replay adds nothing.
-- A null item counts kills.
CREATE FUNCTION analytics_internal.add_minute_count(
    p_stream uuid, p_at bigint, p_creature text, p_item text, p_count bigint
) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    world uuid;
    day bigint := p_at / 86400000 * 86400000;
BEGIN
    SELECT c.world_id INTO STRICT world
    FROM analytics_internal.spool_checkpoint c WHERE c.stream_id = p_stream;
    IF p_item IS NULL THEN
        INSERT INTO analytics_rollup.creature_kills AS total VALUES (world, day, p_creature, p_count)
        ON CONFLICT (world_id, day_ms, creature_key)
        DO UPDATE SET kills = total.kills + EXCLUDED.kills;
    ELSE
        INSERT INTO analytics_rollup.loot_drops AS total
        VALUES (world, day, p_creature, p_item, p_count)
        ON CONFLICT (world_id, day_ms, creature_key, item_key)
        DO UPDATE SET units = total.units + EXCLUDED.units;
    END IF;
END
$$;
REVOKE ALL ON FUNCTION analytics_internal.add_minute_count(uuid,bigint,text,text,bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION analytics_internal.add_minute_count(uuid,bigint,text,text,bigint)
    TO oteryn_analytics_writer;
