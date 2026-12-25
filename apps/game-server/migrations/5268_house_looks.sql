-- Lock-free twins of the House reads that take row locks. A look runs in one read-only
-- snapshot, so its facts agree with each other without a lock. It decides no value: every House
-- writer still proves its session, its access and its property under its own row locks.

-- `game_house_access` (0143, 0228): the role of one Character in one House.
CREATE FUNCTION game_house_access_observed(p_world UUID, p_house TEXT, p_character UUID)
RETURNS TABLE(role TEXT, content_fenced BOOLEAN)
LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT a.role, game_house_access_fence(p_world, p_house)
    FROM game_house_properties p
    LEFT JOIN game_guilds g
        ON g.guild_id = p.owner_guild_id AND g.world_id = p.world_id AND g.state IN (1, 2)
    LEFT JOIN game_guild_members m
        ON m.guild_id = g.guild_id AND m.character_id = p_character
    CROSS JOIN LATERAL (
        SELECT game_house_access_grant(p_world, p_house, p_character) AS granted
    ) q
    CROSS JOIN LATERAL (
        SELECT CASE
            WHEN p.owner_guild_id IS NULL THEN CASE
                WHEN p.owner_character_id IS NULL THEN NULL
                WHEN p.owner_character_id = p_character THEN 'OWNER'
                ELSE q.granted END
            WHEN g.guild_id IS NULL OR p.state NOT IN (3, 4) THEN NULL
            WHEN m.rank_level = 1 THEN 'OWNER'
            WHEN m.rank_level = 2 OR q.granted = 'SUBOWNER' THEN 'SUBOWNER'
            WHEN m.rank_level IS NOT NULL OR q.granted = 'GUEST' THEN 'GUEST'
        END AS role
    ) a
    WHERE p.world_id = p_world AND p.house_key = p_house AND a.role IS NOT NULL
$$;

-- `game_house_podium_fence` (0561): whether the session is the current one of this named House.
CREATE FUNCTION game_house_session_observed(
    p_session UUID, p_character UUID, p_connection_generation NUMERIC,
    p_lease_generation NUMERIC, p_scope_generation NUMERIC, p_node UUID,
    p_node_revision NUMERIC, p_world UUID, p_house TEXT
) RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_durability_reconnect_sessions s
        JOIN game_runtime_scope_assignments a
            ON a.scope_key = game_house_scope_key(s.world_id, s.runtime_scope_house_key)
        JOIN game_character_roots r ON r.character_id = s.character_id
        WHERE s.game_session_id = p_session AND s.character_id = p_character
          AND s.current_generation = p_connection_generation
          AND s.character_lease_generation = p_lease_generation
          AND s.session_state IN (1, 2) AND s.world_id = p_world AND s.runtime_scope_kind = 2
          AND s.runtime_scope_world_id = s.world_id AND s.runtime_scope_channel_id IS NULL
          AND s.runtime_scope_house_key = p_house
          AND s.runtime_scope_instance_id = game_house_scope_instance_id(s.world_id, p_house)
          AND s.scope_ownership_generation = p_scope_generation
          AND a.scope_kind = 2 AND a.world_id = s.world_id AND a.house_key = p_house
          AND a.state = 1 AND a.ownership_generation = s.scope_ownership_generation
          AND a.holder_node_id = p_node AND a.holder_registration_revision = p_node_revision
          AND r.account_id = s.account_id AND r.world_id = s.world_id AND r.lifecycle = 1
    )
$$;

-- `game_house_podium_load_fenced` (0561): no row for a session that is not current.
CREATE FUNCTION game_house_podium_load_observed(
    p_session UUID, p_character UUID, p_connection_generation NUMERIC,
    p_lease_generation NUMERIC, p_scope_generation NUMERIC, p_node UUID,
    p_node_revision NUMERIC, p_world UUID, p_house TEXT
) RETURNS TABLE(
    item_instance_id BYTEA, podium_kind SMALLINT, display_kind SMALLINT, display_key TEXT,
    display_variant JSONB, revision TEXT
) LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT l.* FROM game_house_podium_load(p_world, p_house) l
    WHERE game_house_session_observed(p_session, p_character, p_connection_generation,
        p_lease_generation, p_scope_generation, p_node, p_node_revision, p_world, p_house)
$$;

-- `game_house_podium_target_fenced` (2976): where one live podium stands in this House.
CREATE FUNCTION game_house_podium_target_observed(
    p_session UUID, p_character UUID, p_connection_generation NUMERIC,
    p_lease_generation NUMERIC, p_scope_generation NUMERIC, p_node UUID,
    p_node_revision NUMERIC, p_world UUID, p_house TEXT, p_item UUID
) RETURNS BYTEA LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT h.spatial_position
    FROM game_item_house_interior_locations h
    JOIN game_item_instances i
        ON i.item_instance_id = h.item_instance_id AND i.world_id = h.world_id
    WHERE h.item_instance_id = p_item AND h.world_id = p_world AND h.house_key = p_house
      AND i.lifecycle = 1 AND i.definition_family = 'Item'
      AND game_house_podium_item_kind(i.definition_production_key) IS NOT NULL
      AND game_house_session_observed(p_session, p_character, p_connection_generation,
          p_lease_generation, p_scope_generation, p_node, p_node_revision, p_world, p_house)
$$;

-- The `query` mode of `game_house_move_out_port` (3696). The caller proves the session first.
CREATE FUNCTION game_house_move_out_observed(p_world UUID, p_house TEXT, p_character UUID)
RETURNS JSONB LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT CASE
        WHEN NOT EXISTS (
            SELECT 1 FROM game_house_ownership w
            WHERE w.world_id = p_world AND w.house_key = p_house
              AND game_house_effective_owner(w.world_id, w.house_key) = p_character
        ) THEN jsonb_build_object('refusal', 'not_house_owner')
        ELSE coalesce((
            SELECT jsonb_build_object(
                'operation', o.operation_id, 'state', o.state, 'due', o.due_at,
                'count', coalesce(o.census_count, 0),
                'delivered', (
                    SELECT count(*) FROM game_house_disposition_steps s
                    WHERE s.operation_id = o.operation_id
                ))
            FROM game_house_dispositions o
            WHERE o.world_id = p_world AND o.house_key = p_house
            ORDER BY (o.state <> 4) DESC, o.noticed_at DESC, o.operation_id DESC
            LIMIT 1
        ), jsonb_build_object('state', 0))
    END
$$;

DO $$
DECLARE
    proc TEXT;
BEGIN
    FOREACH proc IN ARRAY ARRAY[
        'game_house_access_observed(UUID, TEXT, UUID)',
        'game_house_session_observed(UUID, UUID, NUMERIC, NUMERIC, NUMERIC, UUID, NUMERIC, UUID, TEXT)',
        'game_house_podium_load_observed(UUID, UUID, NUMERIC, NUMERIC, NUMERIC, UUID, NUMERIC, UUID, TEXT)',
        'game_house_podium_target_observed(UUID, UUID, NUMERIC, NUMERIC, NUMERIC, UUID, NUMERIC, UUID, TEXT, UUID)',
        'game_house_move_out_observed(UUID, TEXT, UUID)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp', proc, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', proc);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime', proc);
    END LOOP;
END $$;
