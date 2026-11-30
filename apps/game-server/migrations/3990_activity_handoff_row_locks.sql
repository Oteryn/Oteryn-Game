-- PostgreSQL requires UPDATE on at least one column for FOR SHARE. The
-- participant and runtime receipt immutability triggers reject every UPDATE.
REVOKE ALL ON game_activity_handoff_participants, game_activity_runtime_entries,
    game_activity_runtime_placements FROM PUBLIC;

GRANT UPDATE (handoff_id) ON game_activity_handoff_participants,
    game_activity_runtime_entries, game_activity_runtime_placements TO oteryn_game_runtime;
