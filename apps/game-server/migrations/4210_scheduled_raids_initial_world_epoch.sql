-- Allow scheduled raids and their activity projections in the initial World epoch.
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
