-- ADM world.get and world.list: the revisions a World runs come from the runtime
-- readiness its Channels published. The readiness guard keeps them only in the
-- encoded publication (admission_authority_guards.rs), so read them from there.

-- Ruleset, content, map and World policy revision of one Channel publication, or
-- NULL when the text is not such a publication. It never raises an error: one
-- unreadable guard must not stop the console from listing Worlds.
CREATE FUNCTION admin_read.runtime_publication_revisions(p_change text)
RETURNS text[] LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE
SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    payload text;
    wire bytea;
    at integer;
    size bigint;
    field integer;
    revisions text[] := '{}';
BEGIN
    payload := p_change::jsonb->>'payload';
    IF payload IS NULL THEN RETURN NULL; END IF;
    wire := decode(translate(payload, '-_', '+/') || repeat('=', (4 - length(payload) % 4) % 4), 'base64');
    -- Runtime key (3) of a Channel scope (1): World and Channel ids.
    IF substring(wire FOR 2) IS DISTINCT FROM decode('0301', 'hex') THEN RETURN NULL; END IF;
    at := 2 + 32;
    -- 1 source authority, 2 decision identity, 3 route revision, 4 observation
    -- revision, 5 ruleset, 6 content, 7 map, 8 World policy.
    FOR field IN 1..8 LOOP
        size := ('x' || encode(substring(wire FROM at + 1 FOR 8), 'hex'))::bit(64)::bigint;
        at := at + 8;
        IF size < 0 OR size > length(wire) - at THEN RETURN NULL; END IF;
        IF field >= 5 THEN
            revisions := revisions || convert_from(substring(wire FROM at + 1 FOR size::integer), 'UTF8');
        END IF;
        at := at + size::integer;
        IF field = 1 THEN
            -- Purpose tag and source revision.
            at := at + 1 + 8;
        ELSIF field = 2 THEN
            -- Observation time and clock uncertainty, then the precondition: a bootstrap
            -- with or without a high-water mark, or an expected publication revision.
            at := at + 8 + 8;
            at := at + CASE get_byte(wire, at)
                WHEN 1 THEN CASE get_byte(wire, at + 1) WHEN 0 THEN 2 WHEN 1 THEN 10 END
                WHEN 2 THEN 9 END;
            -- Publication revision, then the Runtime state (3): generation and ready flag.
            at := at + 8;
            IF at IS NULL OR get_byte(wire, at) <> 3 THEN RETURN NULL; END IF;
            at := at + 1 + 8 + 1;
        ELSIF field = 4 THEN
            -- Protocol major and transport profile.
            at := at + 8 + 8;
        END IF;
    END LOOP;
    RETURN revisions;
EXCEPTION WHEN data_exception OR array_subscript_error THEN
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION admin_read.runtime_publication_revisions(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.runtime_publication_revisions(text) TO oteryn_game_admin_read;

-- One row per World with a ready Channel. Only a Channel whose publication belongs
-- to its current assignment counts. While Channels of one World run different
-- revisions, for example during a rollout, the World has no single one: NULL.
CREATE VIEW admin_read.world_revisions WITH (security_barrier = true) AS
SELECT world_id,
       CASE WHEN bool_and(revisions[1] IS NOT NULL) AND min(revisions[1]) = max(revisions[1])
            THEN min(revisions[1]) END AS ruleset_revision,
       CASE WHEN bool_and(revisions[2] IS NOT NULL) AND min(revisions[2]) = max(revisions[2])
            THEN min(revisions[2]) END AS content_revision,
       CASE WHEN bool_and(revisions[3] IS NOT NULL) AND min(revisions[3]) = max(revisions[3])
            THEN min(revisions[3]) END AS map_revision,
       CASE WHEN bool_and(revisions[4] IS NOT NULL) AND min(revisions[4]) = max(revisions[4])
            THEN min(revisions[4]) END AS policy_revision
  FROM (
      SELECT s.world_id, admin_read.runtime_publication_revisions(g.change_json) AS revisions
        FROM public.game_runtime_scope_assignments s
        JOIN public.game_durability_admission_runtime_guards g USING (scope_key, ownership_generation)
       WHERE s.scope_kind = 1 AND s.state = 1 AND g.ready
       OFFSET 0 -- Decode each publication once.
  ) AS channels
 GROUP BY world_id;
REVOKE ALL ON admin_read.world_revisions FROM PUBLIC;
GRANT SELECT ON admin_read.world_revisions TO oteryn_game_admin_read;
