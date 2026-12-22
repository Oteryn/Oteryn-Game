-- Platform exports an account-wide suspension or warning once per decision revision, also for an
-- account that Game has not seen yet. Keep it. A Character sanction still needs that account's
-- Character, which game_account_sanction_project checks.
ALTER TABLE game_account_sanction_projections
    DROP CONSTRAINT game_account_sanction_projections_account_id_fkey;
