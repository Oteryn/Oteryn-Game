-- Platform exports an account-wide suspension or warning once per decision revision, also for an
-- account that Game has not seen yet. Keep it. A Character sanction still needs that account's
-- Character, which game_account_sanction_project checks.
ALTER TABLE game_account_sanction_projections
    DROP CONSTRAINT game_account_sanction_projections_account_id_fkey;

-- The cursor has already passed the decisions that the earlier projection skipped. Read the
-- sanction stream again from its start; projecting a stored revision again changes nothing.
-- A node of the previous release may still poll after this migration, so the replay is a marker
-- that only a node which keeps those decisions reads and clears.
ALTER TABLE game_platform_stream_cursors
    ADD COLUMN replay_from_start BOOLEAN NOT NULL DEFAULT false;
UPDATE game_platform_stream_cursors SET replay_from_start = true WHERE stream = 1;
