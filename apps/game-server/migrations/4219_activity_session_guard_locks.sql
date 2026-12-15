-- The session guard locks the immutable handoff and placement rows FOR SHARE.
-- PostgreSQL requires UPDATE for row locks. Keep runtime grants append-only
-- and perform the existing proof under the trigger owner's privileges.
DO $migration$
BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_activity_scope_session_guard() SET search_path = pg_catalog, %I, pg_temp',
        current_schema()
    );
END
$migration$;
REVOKE ALL ON FUNCTION game_activity_scope_session_guard() FROM PUBLIC;
ALTER FUNCTION game_activity_scope_session_guard() SECURITY DEFINER;
