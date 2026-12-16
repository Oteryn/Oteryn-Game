CREATE TABLE IF NOT EXISTS game_guild_war_notices (
 notice_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 war_id UUID NOT NULL REFERENCES game_guild_wars,
 guild_id UUID NOT NULL REFERENCES game_guilds,
 occurred_at BIGINT NOT NULL,
 message TEXT NOT NULL CHECK(octet_length(message) BETWEEN 1 AND 255),
 UNIQUE(war_id,guild_id)
);
CREATE INDEX IF NOT EXISTS game_guild_war_notices_guild ON game_guild_war_notices(guild_id,notice_id);
REVOKE ALL ON game_guild_war_notices FROM PUBLIC;
GRANT SELECT ON game_guild_war_notices TO oteryn_game_runtime;
GRANT SELECT ON game_guild_war_notices TO oteryn_game_control;

CREATE TABLE IF NOT EXISTS game_guild_war_notice_cursors (
 character_id UUID NOT NULL REFERENCES game_character_roots,
 guild_id UUID NOT NULL REFERENCES game_guilds,
 notice_id BIGINT NOT NULL REFERENCES game_guild_war_notices,
 PRIMARY KEY(character_id,guild_id)
);
CREATE INDEX IF NOT EXISTS game_guild_war_notice_cursors_guild ON game_guild_war_notice_cursors(guild_id);
CREATE INDEX IF NOT EXISTS game_guild_war_notice_cursors_notice ON game_guild_war_notice_cursors(notice_id);
REVOKE ALL ON game_guild_war_notice_cursors FROM PUBLIC;
GRANT SELECT,INSERT,UPDATE ON game_guild_war_notice_cursors TO oteryn_game_runtime;
GRANT SELECT ON game_guild_war_notice_cursors TO oteryn_game_control;

-- Guild disband removes its roster in bounded batches. Retain the exact membership
-- window so an offline recipient can still read the terminal war notice after cleanup.
CREATE TABLE IF NOT EXISTS game_guild_war_disband_members (
 character_id UUID NOT NULL REFERENCES game_character_roots,
 guild_id UUID NOT NULL REFERENCES game_guilds,
 joined_at BIGINT NOT NULL,
 PRIMARY KEY(character_id,guild_id)
);
CREATE INDEX IF NOT EXISTS game_guild_war_disband_members_guild ON game_guild_war_disband_members(guild_id);
REVOKE ALL ON game_guild_war_disband_members FROM PUBLIC;
GRANT SELECT ON game_guild_war_disband_members TO oteryn_game_runtime,oteryn_game_control;
CREATE OR REPLACE FUNCTION game_guild_war_keep_disband_member() RETURNS TRIGGER LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
 IF EXISTS(SELECT 1 FROM game_guilds WHERE guild_id=OLD.guild_id AND state=3)
 AND (EXISTS(SELECT 1 FROM game_guild_wars WHERE state IN(1,2) AND OLD.guild_id IN(declaring_guild,opposing_guild))
      OR EXISTS(SELECT 1 FROM game_guild_war_notices WHERE guild_id=OLD.guild_id AND occurred_at>=OLD.joined_at))
 THEN
  INSERT INTO game_guild_war_disband_members(character_id,guild_id,joined_at)
  VALUES(OLD.character_id,OLD.guild_id,OLD.joined_at) ON CONFLICT DO NOTHING;
 END IF;
 RETURN OLD;
END $$;
DROP TRIGGER IF EXISTS game_guild_war_keep_disband_member ON game_guild_members;
CREATE TRIGGER game_guild_war_keep_disband_member AFTER DELETE ON game_guild_members
 FOR EACH ROW EXECUTE FUNCTION game_guild_war_keep_disband_member();


-- The terminal war transition and both notices commit with escrow settlement.
CREATE OR REPLACE FUNCTION game_guild_war_record_terminal_notices() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
 INSERT INTO game_guild_war_notices(war_id,guild_id,occurred_at,message)
 SELECT NEW.war_id, side.guild,
        floor(extract(epoch FROM transaction_timestamp())*1000)::bigint,
        format('Your war against %s %s. Final score: %s-%s.',
            opponent.name,
            CASE WHEN NEW.ended_reason IN (3,4) THEN 'was cancelled'
                 WHEN side.score > side.other_score THEN 'was won'
                 WHEN side.score < side.other_score THEN 'was lost'
                 ELSE 'ended in a draw' END,
            side.score, side.other_score)
 FROM (VALUES
   (NEW.declaring_guild, NEW.opposing_guild, NEW.declaring_frags, NEW.opposing_frags),
   (NEW.opposing_guild, NEW.declaring_guild, NEW.opposing_frags, NEW.declaring_frags)
 ) AS side(guild,opponent,score,other_score)
 JOIN game_guilds opponent ON opponent.guild_id=side.opponent
 ON CONFLICT(war_id,guild_id) DO NOTHING;
 RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_guild_war_keep_disband_member(),
 game_guild_war_record_terminal_notices() FROM PUBLIC;
DROP TRIGGER IF EXISTS game_guild_war_record_terminal_notices ON game_guild_wars;
CREATE TRIGGER game_guild_war_record_terminal_notices AFTER UPDATE ON game_guild_wars
 FOR EACH ROW WHEN (OLD.state<>3 AND NEW.state=3)
 EXECUTE FUNCTION game_guild_war_record_terminal_notices();
