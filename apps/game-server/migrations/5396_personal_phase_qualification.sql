-- Only the version of the phase that spent this balance keeps access open.
ALTER TABLE game_world_change_personal_counters
    ADD COLUMN qualified_phase NUMERIC(20,0)
    CHECK (qualified_phase BETWEEN 1 AND 18446744073709551615);
