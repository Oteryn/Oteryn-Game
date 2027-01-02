-- ADM-G14 population metrics and the list of event definitions, for the admin read role.
-- The two daily metrics read one row per committed receipt. A day is released 24 hours after it
-- ended, and a cell with fewer than five accounts is NULL. A NULL cell is withheld, never zero.
CREATE INDEX game_character_created_world_day
    ON public.game_character_operation_receipts (world_id, (occurred_at / 86400000));
CREATE INDEX game_character_death_world_day
    ON public.game_character_death_receipts (death_world_id, (committed_at / 86400000));

CREATE VIEW admin_read.analytics_characters_created_daily WITH (security_barrier = true) AS
SELECT receipt.world_id, receipt.occurred_at / 86400000 AS day,
       CASE WHEN count(DISTINCT receipt.account_id) >= 5 THEN count(*) END AS characters
  FROM public.game_character_operation_receipts receipt
 WHERE receipt.occurred_at / 86400000
     < floor(extract(epoch FROM statement_timestamp()) / 86400)::bigint - 1
 GROUP BY receipt.world_id, receipt.occurred_at / 86400000;

-- The final blow is a creature key, 'player' or 'unknown'. A death without a classification, or
-- with a quarantined one, is unknown.
CREATE VIEW admin_read.analytics_player_deaths_daily WITH (security_barrier = true) AS
SELECT death.death_world_id AS world_id, death.committed_at / 86400000 AS day,
       coalesce(cause.killer_key, 'unknown') AS killer_key,
       CASE WHEN count(DISTINCT root.account_id) >= 5 THEN count(*) END AS deaths
  FROM public.game_character_death_receipts death
  JOIN public.game_character_roots root USING (character_id)
  LEFT JOIN public.game_public_death_classifications cause USING (death_occurrence_id)
 WHERE death.committed_at / 86400000
     < floor(extract(epoch FROM statement_timestamp()) / 86400)::bigint - 1
 GROUP BY death.death_world_id, death.committed_at / 86400000, coalesce(cause.killer_key, 'unknown');

-- The present characters of a World. The base view leaves deleted characters out.
CREATE VIEW admin_read.analytics_level_distribution WITH (security_barrier = true) AS
SELECT banded.world_id, banded.band,
       CASE WHEN count(DISTINCT banded.account_id) >= 5 THEN count(*) END AS characters
  FROM (
      SELECT root.world_id, root.account_id,
             CASE WHEN progression.level IS NULL THEN 'unknown'
                  WHEN progression.level < 8 THEN '1_7'
                  WHEN progression.level < 20 THEN '8_19'
                  WHEN progression.level < 50 THEN '20_49'
                  WHEN progression.level < 100 THEN '50_99'
                  WHEN progression.level < 200 THEN '100_199'
                  WHEN progression.level < 500 THEN '200_499'
                  WHEN progression.level < 1000 THEN '500_999'
                  ELSE '1000_plus' END AS band
        FROM admin_read.character_roots root
        LEFT JOIN public.game_character_progression_state progression USING (character_id)
  ) banded
 GROUP BY banded.world_id, banded.band;

REVOKE ALL ON admin_read.analytics_characters_created_daily,
    admin_read.analytics_player_deaths_daily,
    admin_read.analytics_level_distribution FROM PUBLIC, oteryn_game_admin_agent;
GRANT SELECT ON admin_read.analytics_characters_created_daily,
    admin_read.analytics_player_deaths_daily,
    admin_read.analytics_level_distribution TO oteryn_game_admin_read;

-- One bounded page of the raids that have a schedule in the active reset of the World. `startable`
-- repeats what the scheduler checks in the database. The node checks its own allowlist, the
-- catalogue and the pause between raids as well. The function takes no lock.
CREATE FUNCTION admin_read.event_definitions(p_world uuid, p_after text, p_limit integer) RETURNS jsonb
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
    WITH observed AS (
        SELECT floor(extract(epoch FROM statement_timestamp()) * 1000)::bigint AS at_ms
    ), world_state AS (
        SELECT a.reset_epoch, e.target_digest,
               EXISTS (SELECT 1 FROM public.game_world_raid_scheduler_clocks c
                        WHERE c.world_id = p_world AND c.reset_epoch = a.reset_epoch)
               AND NOT EXISTS (SELECT 1 FROM public.game_world_raid_firings f
                        WHERE f.world_id = p_world AND f.state = 1
                          AND f.raid_key <> 'raid:edron.feroxa'
                          AND NOT EXISTS (SELECT 1 FROM public.game_world_raid_schedule_sources s
                                WHERE s.world_id = f.world_id AND s.raid_key = f.raid_key
                                  AND s.source_kind <> 1))
               AND NOT EXISTS (SELECT 1 FROM public.game_raid_operator_reservations r
                        WHERE r.world_id = p_world AND r.reset_epoch = a.reset_epoch
                          AND NOT r.settled AND r.deadline_ms > o.at_ms) AS free
          FROM observed o
          JOIN public.game_world_reset_active a ON a.world_id = p_world
          JOIN public.game_world_reset_epochs e USING (world_id, reset_epoch)
    ), found AS (
        SELECT s.raid_key, s.revision, s.reset_epoch, s.last_fired_at_ms, w.target_digest,
               (SELECT f.firing_id FROM public.game_world_raid_firings f
                 WHERE f.world_id = s.world_id AND f.raid_key = s.raid_key AND f.state = 1
                 ORDER BY f.firing_id LIMIT 1) AS active_firing_id,
               w.free AND s.raid_key <> 'raid:edron.feroxa' AND octet_length(s.raid_key) <= 128
                   AND s.revision < 18446744073709551615
                   AND EXISTS (SELECT 1 FROM public.game_world_raid_schedule_sources source
                                WHERE source.world_id = s.world_id AND source.raid_key = s.raid_key
                                  AND source.source_kind = 1) AS startable
          FROM world_state w
          JOIN public.game_world_raid_schedules s
            ON s.world_id = p_world AND s.reset_epoch = w.reset_epoch AND NOT s.retired
         WHERE p_after IS NULL OR s.raid_key COLLATE "C" > p_after COLLATE "C"
         ORDER BY s.raid_key COLLATE "C"
         LIMIT least(greatest(p_limit, 1), 100) + 1
    ), page AS (
        SELECT * FROM found ORDER BY raid_key COLLATE "C" LIMIT least(greatest(p_limit, 1), 100)
    )
    SELECT jsonb_build_object(
        'world_id', p_world,
        'observed_at_ms', (SELECT at_ms::text FROM observed),
        'definitions', coalesce((SELECT jsonb_agg(jsonb_build_object(
            'event_definition_id', raid_key,
            'definition_revision', encode(target_digest, 'hex'),
            'state_revision', revision::text, 'reset_epoch', reset_epoch::text,
            'startable', startable, 'active_instance_id', active_firing_id,
            'last_started_at_ms', last_fired_at_ms::text
        ) ORDER BY raid_key COLLATE "C") FROM page), '[]'::jsonb),
        'next_cursor', CASE WHEN (SELECT count(*) FROM found) > (SELECT count(*) FROM page)
            THEN (SELECT raid_key FROM page ORDER BY raid_key COLLATE "C" DESC LIMIT 1) END
    )
$$;
REVOKE ALL ON FUNCTION admin_read.event_definitions(uuid, text, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.event_definitions(uuid, text, integer) TO oteryn_game_admin_read;
