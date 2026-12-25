-- Keep unjustified points for the 70-day Cyclopedia history window.
-- Preserve the existing ledger and world-transfer branches and function settings.
DO $migration$
DECLARE
    definition TEXT := pg_get_functiondef('game_character_pvp_delete_guard()'::regprocedure);
    old_cutoff CONSTANT TEXT := $cutoff$OLD.committed_at < clock_timestamp() - INTERVAL '45 days'$cutoff$;
    new_cutoff CONSTANT TEXT := $cutoff$OLD.committed_at < clock_timestamp() - INTERVAL '1680 hours'$cutoff$;
BEGIN
    IF length(definition) - length(replace(definition, old_cutoff, '')) <> length(old_cutoff) THEN
        RAISE EXCEPTION 'expected exactly one unjustified PvP point delete cutoff';
    END IF;
    EXECUTE replace(definition, old_cutoff, new_cutoff);
END
$migration$;
