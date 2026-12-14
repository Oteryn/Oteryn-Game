-- PostgreSQL requires UPDATE on at least one column for FOR SHARE. Runtime
-- holds SELECT (and INSERT) only on the boss room catalogue and its scoped
-- publications, both of which are insert-once for runtime. These owner
-- functions keep the row locks of the boss room and difficulty reads without
-- giving runtime any UPDATE privilege on those tables.
CREATE FUNCTION game_boss_room_catalogue_read_locked(p_boss TEXT, p_unpublished_only BOOLEAN)
RETURNS SETOF game_boss_room_catalogue
LANGUAGE sql VOLATILE SECURITY DEFINER AS $$
    SELECT c.*
    FROM game_boss_room_catalogue AS c
    WHERE c.boss_key = p_boss AND c.enabled
      AND (NOT p_unpublished_only OR NOT EXISTS (
          SELECT 1 FROM game_boss_room_publications AS p WHERE p.boss_key = c.boss_key
      ))
    FOR SHARE OF c
$$;

CREATE FUNCTION game_boss_room_publication_read_locked(
    p_world UUID, p_boss TEXT, p_revision TEXT, p_frame BYTEA, p_map BYTEA, p_artifact BYTEA
)
RETURNS SETOF game_boss_room_publications
LANGUAGE sql VOLATILE SECURITY DEFINER AS $$
    SELECT p.*
    FROM game_boss_room_publications AS p
    WHERE p.world_id = p_world AND p.boss_key = p_boss AND p.content_revision = p_revision
      AND p.origin_frame_digest = p_frame AND p.origin_map_digest = p_map
      AND p.server_artifact_digest = p_artifact AND p.enabled
    FOR SHARE OF p
$$;

DO $$
DECLARE
    signature TEXT;
BEGIN
    FOREACH signature IN ARRAY ARRAY[
        'game_boss_room_catalogue_read_locked(TEXT, BOOLEAN)',
        'game_boss_room_publication_read_locked(UUID, TEXT, TEXT, BYTEA, BYTEA, BYTEA)'
    ] LOOP
        EXECUTE format(
            'ALTER FUNCTION %s SET search_path = pg_catalog, %I, pg_temp',
            signature, current_schema()
        );
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', signature);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime', signature);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_control', signature);
    END LOOP;
END $$;
