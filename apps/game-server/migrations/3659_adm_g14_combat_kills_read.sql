-- ADM-G14. Reuse the authoritative, retention-fenced rollup from migration 1355.
-- The read role receives only World, UTC day and public creature dimensions.
CREATE VIEW admin_read.analytics_creature_daily_kills WITH (security_barrier = true) AS
SELECT kills.world_id, kills.day_start, kills.creature_key, kills.boss, kills.killed
FROM public.game_statistics_creature_daily_kills AS kills
JOIN public.game_statistics_kill_days AS days USING (world_id, day_start)
JOIN public.game_statistics_kill_worlds AS worlds USING (world_id)
WHERE NOT days.erased
  AND worlds.coverage_from_ms <= kills.day_start * 1000
  AND kills.day_start + 86400 + 34560000 > extract(epoch FROM statement_timestamp());

REVOKE ALL ON admin_read.analytics_creature_daily_kills FROM PUBLIC, oteryn_game_admin_agent;
GRANT SELECT ON admin_read.analytics_creature_daily_kills TO oteryn_game_admin_read;

-- The property spine enforces that states 3–5 have a canonical owner.
-- Preserve World totals while keeping character, account, guild and house IDs private.
CREATE VIEW admin_read.analytics_house_occupancy WITH (security_barrier = true) AS
SELECT world_id, count(*) FILTER (WHERE state IN (3, 4, 5)) AS occupied, count(*) AS total
FROM public.game_house_properties
WHERE state <> 6
GROUP BY world_id;

REVOKE ALL ON admin_read.analytics_house_occupancy FROM PUBLIC, oteryn_game_admin_agent;
GRANT SELECT ON admin_read.analytics_house_occupancy TO oteryn_game_admin_read;
