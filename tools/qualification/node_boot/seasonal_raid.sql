-- Only for the disposable qualification Worlds, before assignment and admission.
-- From 20 to 27 December the scheduler fires the Grynch Clan raid once after every server save,
-- so shortly after each boot, on the Thais street where the qualification characters start.
-- Retire that one schedule: the rows must not depend on the date of the run.
INSERT INTO game_world_raid_schedules
    (world_id, raid_key, revision, reset_epoch, check_ordinal, next_firing_ordinal,
     next_check_at_ms, last_fired_at_ms, last_fixed_slot_ms, retired)
VALUES ($1, 'oteryn:raid.raid.grynch_clan_goblin_invasion', 1, 0, 0, 1, 60000, NULL, NULL, true)
RETURNING retired::text;
