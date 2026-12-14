-- A Game control importer installs a complete, leased roster for this database's
-- environment. A runtime assignment alone cannot prove world coverage.
CREATE TABLE game_broadcast_topology (
    world_id uuid PRIMARY KEY CHECK (public.game_node_is_uuid_v7(world_id)),
    revision bigint NOT NULL CHECK (revision > 0),
    channel_ids uuid[] NOT NULL CHECK (array_ndims(channel_ids) = 1 AND cardinality(channel_ids) BETWEEN 1 AND 128),
    valid_until timestamptz NOT NULL CHECK (isfinite(valid_until)),
    enabled boolean NOT NULL DEFAULT false
);

CREATE TABLE game_broadcast_templates (
    template_id text NOT NULL CHECK (template_id ~ '^[a-z][a-z0-9_]{0,31}$'),
    locale text NOT NULL CHECK (locale ~ '^[a-z]{2,3}(-[A-Z]{2})?$'),
    revision bigint NOT NULL CHECK (revision > 0),
    body text NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 1024),
    enabled boolean NOT NULL DEFAULT false,
    PRIMARY KEY (template_id, locale)
);

CREATE FUNCTION game_broadcast_guard_topology() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    IF EXISTS (
        SELECT FROM unnest(NEW.channel_ids) AS c(id)
        WHERE id IS NULL OR NOT public.game_node_is_uuid_v7(id)
    ) OR cardinality(NEW.channel_ids) <> (SELECT count(DISTINCT id) FROM unnest(NEW.channel_ids) AS c(id)) THEN
        RAISE EXCEPTION 'invalid broadcast channel roster' USING ERRCODE = '23514';
    END IF;
    IF TG_OP = 'UPDATE' AND (
        NEW.world_id <> OLD.world_id OR NEW.revision < OLD.revision OR (
            NEW.revision = OLD.revision AND
            (NEW.channel_ids, NEW.enabled) IS DISTINCT FROM (OLD.channel_ids, OLD.enabled)
        )
    ) THEN
        RAISE EXCEPTION 'broadcast topology revision must advance' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER game_broadcast_topology_guard BEFORE INSERT OR UPDATE ON game_broadcast_topology
FOR EACH ROW EXECUTE FUNCTION game_broadcast_guard_topology();

CREATE FUNCTION game_broadcast_guard_template() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    IF (NEW.template_id, NEW.locale) IS DISTINCT FROM (OLD.template_id, OLD.locale)
        OR NEW.revision <= OLD.revision THEN
        RAISE EXCEPTION 'broadcast template revision must advance' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER game_broadcast_template_guard BEFORE UPDATE ON game_broadcast_templates
FOR EACH ROW EXECUTE FUNCTION game_broadcast_guard_template();

-- Lock the evidence for the caller's transaction without giving runtime
-- ownership of the roster or template catalog.
CREATE FUNCTION game_broadcast_lock_topology(p_world uuid)
RETURNS TABLE(revision text, channels text[], lease_ms bigint)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT t.revision::text,
           ARRAY(SELECT id::text FROM unnest(t.channel_ids) AS c(id) ORDER BY id),
           floor(extract(epoch FROM t.valid_until) * 1000)::bigint
    FROM public.game_broadcast_topology t
    WHERE t.world_id = p_world AND t.enabled AND t.valid_until > clock_timestamp()
    FOR SHARE OF t NOWAIT
$$;

CREATE FUNCTION game_broadcast_lock_template(p_template text, p_locale text)
RETURNS TABLE(revision text, body text)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT t.revision::text, t.body
    FROM public.game_broadcast_templates t
    WHERE t.template_id = p_template AND t.locale = p_locale AND t.enabled
    FOR SHARE OF t NOWAIT
$$;

REVOKE ALL ON game_broadcast_topology, game_broadcast_templates FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_broadcast_topology, game_broadcast_templates TO oteryn_game_control;
REVOKE ALL ON FUNCTION game_broadcast_guard_topology(), game_broadcast_guard_template(),
    game_broadcast_lock_topology(uuid), game_broadcast_lock_template(text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_broadcast_lock_topology(uuid), game_broadcast_lock_template(text, text)
    TO oteryn_game_runtime;
