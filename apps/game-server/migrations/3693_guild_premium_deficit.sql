-- GUILDS_V1 §4: reason 4 records the daily Premium job's overdue deficit.
ALTER TABLE game_guild_job_checkpoints
    DROP CONSTRAINT game_guild_job_checkpoints_reason_check,
    ADD CONSTRAINT game_guild_job_checkpoints_reason_check CHECK (reason IN (1, 2, 3, 4));

CREATE OR REPLACE FUNCTION game_guild_job_start_allowed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE g game_guilds%ROWTYPE;n BIGINT;
BEGIN
 SELECT * INTO g FROM game_guilds WHERE guild_id=NEW.guild_id;
 n=floor(extract(epoch FROM transaction_timestamp())*1000)::bigint;
 IF NOT FOUND OR g.world_id<>NEW.world_id OR g.revision<>NEW.previous_revision
    OR NEW.occurred_at<>n OR NEW.created_xact_id<>pg_current_xact_id()
    OR NOT ((NEW.reason=1 AND g.state=1 AND n>g.formation_deadline)
       OR (NEW.reason=2 AND g.state=2 AND g.vice_deficit_since IS NOT NULL
          AND n::numeric-g.vice_deficit_since::numeric>1209600000)
       OR (NEW.reason=4 AND g.state=2 AND g.premium_deficit_since IS NOT NULL
          AND n::numeric-g.premium_deficit_since::numeric>1209600000)
       OR (NEW.reason=3 AND g.state IN(1,2) AND EXISTS(
          SELECT 1 FROM game_guild_operations o WHERE o.created_xact_id=pg_current_xact_id()
            AND o.action=13 AND o.result=0 AND o.guild_id=g.guild_id AND o.world_id=g.world_id
            AND o.previous_revision=NEW.previous_revision AND o.revision=NEW.revision AND o.disband_confirmation=g.name)))
    OR (NEW.reason<>3 AND EXISTS(SELECT 1 FROM game_guild_operations WHERE created_xact_id=pg_current_xact_id())) THEN
  RAISE EXCEPTION 'Guild job requires its due locked Guild and exact database time' USING ERRCODE='23514';END IF;
 RETURN NEW;
END $$;
