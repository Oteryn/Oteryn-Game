-- The look for due House work reads tables and a clock helper the runtime role has no rights on,
-- so it runs as their owner and answers one boolean.
CREATE FUNCTION game_house_work_due(p_world UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE SECURITY DEFINER AS $$
  SELECT EXISTS(SELECT 1 FROM game_house_dispositions
      WHERE world_id=p_world AND state IN(1,2)
        AND due_at<=game_house_calendar_milliseconds(statement_timestamp()))
    OR EXISTS(SELECT 1 FROM game_house_admin_jobs WHERE world_id=p_world)
    OR EXISTS(SELECT 1 FROM game_house_properties q
      WHERE q.world_id=p_world AND q.kind='guildhall' AND (
        (q.owner_guild_id IS NOT NULL AND (q.paid_until<=clock_timestamp() OR q.state=5
          OR EXISTS(SELECT 1 FROM game_house_dispositions d WHERE d.world_id=q.world_id
               AND d.house_key=q.house_key AND d.state=3 AND d.released_at IS NULL)
          OR EXISTS(SELECT 1 FROM game_guilds g WHERE g.guild_id=q.owner_guild_id AND g.state=3)))
        OR EXISTS(SELECT 1 FROM game_house_auctions a WHERE a.world_id=q.world_id
             AND a.house_key=q.house_key
             AND (a.ends_at<=clock_timestamp() OR EXISTS(SELECT 1 FROM game_house_bids b
               JOIN game_guilds g ON g.guild_id=b.guild_id
               WHERE b.auction_id=a.auction_id AND b.state=1 AND g.state=3))
             AND (NOT a.settled OR EXISTS(SELECT 1 FROM game_house_bids b
               WHERE b.auction_id=a.auction_id AND b.state=1)))))
$$;

DO $$
BEGIN
    EXECUTE format('ALTER FUNCTION game_house_work_due(UUID) SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $$;
REVOKE ALL ON FUNCTION game_house_work_due(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_house_work_due(UUID) TO oteryn_game_runtime;
