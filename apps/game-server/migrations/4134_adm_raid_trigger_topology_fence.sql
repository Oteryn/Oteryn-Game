-- Keep the assigned World channel set stable through raid trigger admission.
-- Runtime can hold this lock without receiving assignment write privileges.
CREATE FUNCTION game_raid_lock_operator_trigger_topology() RETURNS void
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    LOCK TABLE game_runtime_scope_assignments IN SHARE MODE NOWAIT;
END $$;

DO $$ BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_raid_lock_operator_trigger_topology() SET search_path=pg_catalog,%I,pg_temp',
        current_schema());
END $$;

REVOKE ALL ON FUNCTION game_raid_lock_operator_trigger_topology() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_raid_lock_operator_trigger_topology() TO oteryn_game_runtime;
