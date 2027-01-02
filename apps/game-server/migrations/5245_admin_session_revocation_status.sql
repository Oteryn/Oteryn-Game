-- GPO-4 read side: did the Game apply one Platform revocation, and is a revoked session of the
-- account still open. NULL when the account has no Character in the World, and when the receipt
-- belongs to another account. Point reads in one snapshot, no lock.
CREATE FUNCTION admin_read.account_session_revocation_status(
    p_world uuid, p_account uuid, p_revocation uuid) RETURNS jsonb
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    SELECT CASE
        WHEN r.account_id IS DISTINCT FROM p_account AND r.revocation_id IS NOT NULL THEN NULL
        -- A live Character is an index probe. The other lifecycles scan the World.
        WHEN NOT CASE WHEN EXISTS (
                SELECT 1 FROM public.game_character_roots
                 WHERE world_id = p_world AND account_id = p_account AND lifecycle = 1) THEN true
            ELSE EXISTS (
                SELECT 1 FROM public.game_character_roots
                 WHERE world_id = p_world AND account_id = p_account) END THEN NULL
        ELSE jsonb_build_object(
            'state', CASE WHEN r.revocation_id IS NULL THEN 'not_received'
                          WHEN s.game_session_id IS NULL THEN 'applied_no_revoked_session'
                          ELSE 'applied_release_pending' END,
            'cause', r.cause,
            'native_security_generation', r.native_security_generation::text,
            'effective_at_ms', r.effective_at_ms::text,
            'account_floor_generation', f.native_security_generation::text,
            'open_session', CASE WHEN s.world_id = p_world THEN jsonb_build_object(
                'world_id', s.world_id, 'character_id', s.character_id,
                'session_generation', s.current_generation::text,
                'control', CASE s.session_state WHEN 2 THEN 'connected' ELSE 'lost' END) END,
            'open_session_outside_scope', coalesce(s.world_id <> p_world, false),
            'stream_last_read_at_ms', floor(extract(epoch FROM c.advanced_at) * 1000)::bigint::text,
            -- SECURITY_REVOCATION_FRESHNESS_MS, the bound the Game uses for a reconnect.
            'stream_fresh', coalesce(statement_timestamp() - c.advanced_at
                BETWEEN interval '0' AND interval '30 seconds', false),
            'observed_at_ms', floor(extract(epoch FROM statement_timestamp()) * 1000)::bigint::text
        )
    END
    FROM (SELECT 1) anchor
    LEFT JOIN public.game_security_revocations r ON r.revocation_id = p_revocation
    LEFT JOIN public.game_security_revocation_floors f ON f.account_id = p_account
    LEFT JOIN public.game_platform_stream_cursors c ON c.stream = 3
    -- At most one session of an account is open (game_durability_one_nonterminal_session_per_account).
    LEFT JOIN public.game_durability_reconnect_sessions s ON s.account_id = p_account
        AND s.session_state IN (1, 2) AND public.game_security_session_revoked(s.game_session_id)
$$;
REVOKE ALL ON FUNCTION admin_read.account_session_revocation_status(uuid, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.account_session_revocation_status(uuid, uuid, uuid)
    TO oteryn_game_admin_read;
