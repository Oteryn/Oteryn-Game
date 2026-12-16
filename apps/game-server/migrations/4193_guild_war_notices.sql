CREATE TABLE game_guild_war_notices (
 notice_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
 war_id UUID NOT NULL REFERENCES game_guild_wars,
 guild_id UUID NOT NULL REFERENCES game_guilds,
 occurred_at BIGINT NOT NULL,
 message TEXT NOT NULL CHECK(octet_length(message) BETWEEN 1 AND 255),
 UNIQUE(war_id,guild_id)
);
CREATE INDEX game_guild_war_notices_guild ON game_guild_war_notices(guild_id,notice_id);
REVOKE ALL ON game_guild_war_notices FROM PUBLIC;
GRANT SELECT,INSERT ON game_guild_war_notices TO oteryn_game_runtime;
GRANT SELECT ON game_guild_war_notices TO oteryn_game_control;

CREATE TABLE game_guild_war_notice_cursors (
 character_id UUID NOT NULL REFERENCES game_character_roots,
 guild_id UUID NOT NULL REFERENCES game_guilds,
 notice_id BIGINT NOT NULL REFERENCES game_guild_war_notices,
 PRIMARY KEY(character_id,guild_id)
);
CREATE INDEX game_guild_war_notice_cursors_guild ON game_guild_war_notice_cursors(guild_id);
CREATE INDEX game_guild_war_notice_cursors_notice ON game_guild_war_notice_cursors(notice_id);
REVOKE ALL ON game_guild_war_notice_cursors FROM PUBLIC;
GRANT SELECT,INSERT,UPDATE ON game_guild_war_notice_cursors TO oteryn_game_runtime;
GRANT SELECT ON game_guild_war_notice_cursors TO oteryn_game_control;

-- Guild disband removes its roster in bounded batches. Retain the exact membership
-- window so an offline recipient can still read the terminal war notice after cleanup.
CREATE TABLE game_guild_war_disband_members (
 character_id UUID NOT NULL REFERENCES game_character_roots,
 guild_id UUID NOT NULL REFERENCES game_guilds,
 joined_at BIGINT NOT NULL,
 PRIMARY KEY(character_id,guild_id)
);
CREATE INDEX game_guild_war_disband_members_guild ON game_guild_war_disband_members(guild_id);
REVOKE ALL ON game_guild_war_disband_members FROM PUBLIC;
GRANT SELECT ON game_guild_war_disband_members TO oteryn_game_runtime,oteryn_game_control;
CREATE FUNCTION game_guild_war_keep_disband_member() RETURNS TRIGGER LANGUAGE plpgsql SECURITY DEFINER SET search_path FROM CURRENT AS $$
BEGIN
 IF EXISTS(SELECT 1 FROM game_guilds WHERE guild_id=OLD.guild_id AND state=3)
 AND (EXISTS(SELECT 1 FROM game_guild_wars WHERE state IN(1,2) AND OLD.guild_id IN(declaring_guild,opposing_guild))
      OR EXISTS(SELECT 1 FROM game_guild_war_notices WHERE guild_id=OLD.guild_id AND occurred_at>=OLD.joined_at))
 THEN
  INSERT INTO game_guild_war_disband_members(character_id,guild_id,joined_at)
  VALUES(OLD.character_id,OLD.guild_id,OLD.joined_at);
 END IF;
 RETURN OLD;
END $$;
CREATE TRIGGER game_guild_war_keep_disband_member AFTER DELETE ON game_guild_members
 FOR EACH ROW EXECUTE FUNCTION game_guild_war_keep_disband_member();

CREATE FUNCTION game_war_end_notices() RETURNS TRIGGER LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
 INSERT INTO game_guild_war_notices(war_id,guild_id,occurred_at,message)
 SELECT NEW.war_id,side.guild_id,floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
   format('Your war against %s %s. Final score: %s-%s.',g.name,
     CASE WHEN NEW.ended_reason IN (3,4) THEN 'was cancelled'
          WHEN score>other THEN 'was won' WHEN score<other THEN 'was lost'
          ELSE 'ended in a draw' END, score,other)
 FROM (VALUES (NEW.declaring_guild,NEW.opposing_guild,NEW.declaring_frags,NEW.opposing_frags),
              (NEW.opposing_guild,NEW.declaring_guild,NEW.opposing_frags,NEW.declaring_frags))
      AS side(guild_id,opponent,score,other)
 JOIN game_guilds g ON g.guild_id=side.opponent;
 RETURN NEW;
END $$;
CREATE TRIGGER game_war_end_notices AFTER UPDATE OF state ON game_guild_wars
 FOR EACH ROW WHEN (OLD.state<>3 AND NEW.state=3) EXECUTE FUNCTION game_war_end_notices();
