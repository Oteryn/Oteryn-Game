-- The migration owner publishes the active public-key fingerprint. An empty
-- catalog disables fast reconnect until the first fingerprint is provisioned.
CREATE TABLE public.game_reconnect_signing_key (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    active_fingerprint TEXT CHECK (active_fingerprint ~ '^[A-Za-z0-9_-]{43}$')
);

INSERT INTO public.game_reconnect_signing_key DEFAULT VALUES;

REVOKE ALL ON public.game_reconnect_signing_key FROM PUBLIC, oteryn_game_runtime;

-- PostgreSQL requires UPDATE privilege for a locking SELECT. Expose only the
-- comparison and transaction-scoped lock to the runtime role.
CREATE FUNCTION public.game_lock_reconnect_signing_key(expected_fingerprint TEXT)
RETURNS BOOLEAN
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT COALESCE((
        SELECT active_fingerprint = expected_fingerprint
        FROM public.game_reconnect_signing_key
        WHERE singleton
        FOR SHARE
    ), FALSE);
$$;

REVOKE ALL ON FUNCTION public.game_lock_reconnect_signing_key(TEXT) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_lock_reconnect_signing_key(TEXT) TO oteryn_game_runtime;
