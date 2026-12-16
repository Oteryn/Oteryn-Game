-- Owner decision 2026-12-15: scheduled raids may fire in the initial World
-- epoch for any authored raid key. This supersedes the key-specific epoch-zero
-- exception established in 2852, and covers scheduler clocks and activity.
ALTER TABLE game_world_raid_scheduler_clocks
    DROP CONSTRAINT IF EXISTS game_world_raid_scheduler_clocks_reset_epoch_check,
    ADD CONSTRAINT game_world_raid_scheduler_clocks_reset_epoch_check
        CHECK (reset_epoch BETWEEN 0 AND 18446744073709551615);

ALTER TABLE game_world_raid_activity
    DROP CONSTRAINT IF EXISTS game_world_raid_activity_reset_epoch_check,
    ADD CONSTRAINT game_world_raid_activity_reset_epoch_check
        CHECK (reset_epoch BETWEEN 0 AND 18446744073709551615);

ALTER TABLE game_world_raid_schedules
    DROP CONSTRAINT IF EXISTS game_world_raid_schedules_reset_epoch_check,
    ADD CONSTRAINT game_world_raid_schedules_reset_epoch_check
        CHECK (reset_epoch BETWEEN 0 AND 18446744073709551615);

ALTER TABLE game_world_raid_firings
    DROP CONSTRAINT IF EXISTS game_world_raid_firings_reset_epoch_check,
    ADD CONSTRAINT game_world_raid_firings_reset_epoch_check
        CHECK (reset_epoch BETWEEN 0 AND 18446744073709551615);

REVOKE ALL ON game_world_raid_scheduler_clocks, game_world_raid_activity,
    game_world_raid_schedules, game_world_raid_firings FROM PUBLIC;
-- The ALTER TABLE statements preserve the existing runtime and control grants.
