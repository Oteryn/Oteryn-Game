-- An unanswered declaration that was refused ends at the time of the refusal.
CREATE INDEX game_guild_wars_refusal_cooldown ON game_guild_wars
 (world_id,LEAST(declaring_guild,opposing_guild),GREATEST(declaring_guild,opposing_guild),ends_at)
 WHERE ended_reason=3;

-- Keep cooldowns for refusals that were already announced before the upgrade.
UPDATE game_guild_wars w SET ends_at=n.occurred_at
FROM (
 SELECT war_id,min(occurred_at) AS occurred_at FROM game_guild_war_notices
 WHERE occurred_at>floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-604800000
 GROUP BY war_id
) n
WHERE w.war_id=n.war_id AND w.state=3 AND w.ended_reason=3 AND w.ends_at IS NULL;
