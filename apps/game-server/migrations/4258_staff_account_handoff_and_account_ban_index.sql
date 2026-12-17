-- Staff actions on result revision 2 hand an account ban or lift to Platform.
-- The handoff accepts an account that Game has never admitted only when no
-- Character or live reconnect session exists for it.
CREATE FUNCTION game_admin_staff_unseen_account(p_account uuid)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    LOCK TABLE public.game_durability_reconnect_sessions IN EXCLUSIVE MODE NOWAIT;
    PERFORM 1 FROM public.game_character_account_guards WHERE account_id = p_account FOR UPDATE NOWAIT;
    RETURN NOT EXISTS (
        SELECT FROM public.game_character_roots WHERE account_id = p_account AND lifecycle = 1
    ) AND NOT EXISTS (
        SELECT FROM public.game_durability_reconnect_sessions WHERE account_id = p_account AND session_state IN (1, 2)
    );
END
$$;
REVOKE ALL ON FUNCTION game_admin_staff_unseen_account(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_staff_unseen_account(uuid) TO oteryn_game_admin_agent;

-- Keep the Platform account-ban cut in the existing revocation journal.
CREATE INDEX game_security_revocations_account_ban
    ON game_security_revocations(account_id, effective_at_ms DESC) WHERE cause = 3;
