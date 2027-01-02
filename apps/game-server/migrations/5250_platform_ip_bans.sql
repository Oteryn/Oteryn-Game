-- IP bans v2 (Platform amendment of 2026-11-29): the private address projection, its receipts and
-- results, and the freshness proof the admission fence reads. Everything is off until an operator
-- sets the configuration row. A source address is stored here and in the private command bytes
-- only; no audit, log, metric, export or administration role reads it.
CREATE TABLE game_platform_ip_ban_configuration (
 singleton BOOLEAN PRIMARY KEY CHECK(singleton), enabled BOOLEAN NOT NULL DEFAULT false,
 supported_policy_revision BIGINT CHECK(supported_policy_revision>0),
 -- The proven bound between this database's clock and Platform's.
 clock_uncertainty_ms BIGINT NOT NULL DEFAULT 1000 CHECK(clock_uncertainty_ms BETWEEN 0 AND 5000)
);
INSERT INTO game_platform_ip_ban_configuration(singleton) VALUES(true);

-- Its row lock orders every decision and every cursor move. stream_epoch is the highest epoch
-- seen. The checkpoint counts only for the recovery generation it was proven in.
CREATE TABLE game_platform_ip_ban_state (
 singleton BOOLEAN PRIMARY KEY CHECK(singleton),
 stream_epoch BIGINT NOT NULL DEFAULT 0 CHECK(stream_epoch>=0),
 stream_position BIGINT NOT NULL DEFAULT 0 CHECK(stream_position>=0),
 checkpoint_position BIGINT CHECK(checkpoint_position>=0),
 checkpoint_complete_ms BIGINT CHECK(checkpoint_complete_ms>0),
 checkpoint_generation NUMERIC(20,0) CHECK(checkpoint_generation BETWEEN 1 AND 18446744073709551615),
 reconcile_cursor TEXT CHECK(reconcile_cursor ~ '^v2:[1-9][0-9]{0,18}:[1-9][0-9]{0,18}$'),
 CHECK(stream_position=0 OR stream_epoch>0),
 CHECK((checkpoint_position IS NULL)=(checkpoint_complete_ms IS NULL)),
 CHECK((checkpoint_position IS NULL)=(checkpoint_generation IS NULL))
);
INSERT INTO game_platform_ip_ban_state(singleton) VALUES(true);

CREATE TABLE game_platform_ip_ban_streams (
 sanction_stream_id UUID PRIMARY KEY CHECK(game_character_is_uuid_v7(sanction_stream_id)),
 decision_revision BIGINT NOT NULL CHECK(decision_revision>0),
 source_address TEXT NOT NULL CHECK(octet_length(source_address) BETWEEN 2 AND 39),
 state TEXT NOT NULL CHECK(state IN('PENDING','ACTIVE','REVOKED','EXPIRED')),
 effective_at_ms BIGINT NOT NULL CHECK(effective_at_ms>0),
 expires_at_ms BIGINT NOT NULL CHECK(expires_at_ms>effective_at_ms),
 reason_code INTEGER NOT NULL CHECK(reason_code BETWEEN 1 AND 65535),
 policy_revision BIGINT NOT NULL CHECK(policy_revision>0)
);
CREATE INDEX game_platform_ip_ban_streams_source
 ON game_platform_ip_ban_streams(source_address,expires_at_ms) WHERE state IN('PENDING','ACTIVE');

CREATE TABLE game_platform_ip_ban_receipts (
 operation_id UUID PRIMARY KEY CHECK(game_character_is_uuid_v7(operation_id)),
 sanction_stream_id UUID NOT NULL CHECK(game_character_is_uuid_v7(sanction_stream_id)),
 command_bytes BYTEA NOT NULL CHECK(octet_length(command_bytes) BETWEEN 1 AND 1024),
 command_digest TEXT NOT NULL CHECK(command_digest ~ '^[0-9a-f]{64}$'),
 result_bytes BYTEA NOT NULL CHECK(octet_length(result_bytes) BETWEEN 1 AND 1024),
 pending_retry_at_ms BIGINT CHECK(pending_retry_at_ms>0)
);
CREATE INDEX game_platform_ip_ban_pending_due
 ON game_platform_ip_ban_receipts(pending_retry_at_ms,operation_id) WHERE pending_retry_at_ms IS NOT NULL;

-- Every result ever attested, kept under its generation, and the outbox of the publisher. A held
-- row was refused by Platform or superseded by a later generation; it is never sent again.
CREATE TABLE game_platform_ip_ban_results (
 delivery_position BIGSERIAL UNIQUE,
 operation_id UUID NOT NULL REFERENCES game_platform_ip_ban_receipts(operation_id),
 recovery_generation BIGINT NOT NULL CHECK(recovery_generation>0),
 receipt_revision INTEGER NOT NULL CHECK(receipt_revision BETWEEN 1 AND 65535),
 result_bytes BYTEA NOT NULL CHECK(octet_length(result_bytes) BETWEEN 1 AND 1024),
 acknowledged BOOLEAN NOT NULL DEFAULT false, held BOOLEAN NOT NULL DEFAULT false,
 PRIMARY KEY(operation_id,recovery_generation,receipt_revision)
);
CREATE INDEX game_platform_ip_ban_results_due
 ON game_platform_ip_ban_results(delivery_position) WHERE NOT acknowledged AND NOT held;

-- Different bytes under a decided operation: local evidence by digest, never another result.
CREATE TABLE game_platform_ip_ban_conflicts (
 operation_id UUID NOT NULL REFERENCES game_platform_ip_ban_receipts(operation_id),
 command_digest TEXT NOT NULL CHECK(command_digest ~ '^[0-9a-f]{64}$'),
 PRIMARY KEY(operation_id,command_digest)
);

CREATE FUNCTION game_platform_ip_ban_receipt_immutable() RETURNS trigger
 LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$ BEGIN
 IF (NEW.operation_id,NEW.sanction_stream_id,NEW.command_bytes,NEW.command_digest)
  IS DISTINCT FROM (OLD.operation_id,OLD.sanction_stream_id,OLD.command_bytes,OLD.command_digest) THEN
  RAISE EXCEPTION 'ip ban command binding is immutable' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER game_platform_ip_ban_receipt_immutable BEFORE UPDATE ON game_platform_ip_ban_receipts
 FOR EACH ROW EXECUTE FUNCTION game_platform_ip_ban_receipt_immutable();
CREATE FUNCTION game_platform_ip_ban_result_immutable() RETURNS trigger
 LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$ BEGIN
 IF (NEW.operation_id,NEW.recovery_generation,NEW.receipt_revision,NEW.result_bytes,NEW.delivery_position)
  IS DISTINCT FROM (OLD.operation_id,OLD.recovery_generation,OLD.receipt_revision,OLD.result_bytes,OLD.delivery_position) THEN
  RAISE EXCEPTION 'ip ban result binding is immutable' USING ERRCODE='23514';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER game_platform_ip_ban_result_immutable BEFORE UPDATE ON game_platform_ip_ban_results
 FOR EACH ROW EXECUTE FUNCTION game_platform_ip_ban_result_immutable();

-- May a connection from this address enter now? Without a complete projection proven within the
-- last 30 seconds in the current recovery generation nobody enters. With an uncertain clock a ban
-- starts early and ends late, so an ambiguous moment refuses.
CREATE FUNCTION game_ip_ban_admits(p_source TEXT) RETURNS BOOLEAN LANGUAGE sql VOLATILE
 SET search_path=pg_catalog,public AS $$
 SELECT COALESCE((
  SELECT p_source IS NOT NULL AND c.enabled AND c.supported_policy_revision IS NOT NULL
   AND s.checkpoint_generation=(SELECT max(a.recovery_generation) FROM game_character_recovery_admissions a)
   AND s.stream_position>=s.checkpoint_position
   AND s.checkpoint_complete_ms<=t.now_ms+c.clock_uncertainty_ms
   AND t.now_ms+c.clock_uncertainty_ms-s.checkpoint_complete_ms<=30000
   AND NOT EXISTS(
    SELECT 1 FROM game_platform_ip_ban_streams b
     WHERE b.source_address=p_source AND b.state IN('PENDING','ACTIVE')
      AND b.effective_at_ms<=t.now_ms+c.clock_uncertainty_ms
      AND b.expires_at_ms>t.now_ms-c.clock_uncertainty_ms)
  FROM game_platform_ip_ban_configuration c CROSS JOIN game_platform_ip_ban_state s
   CROSS JOIN LATERAL (SELECT game_platform_enforcement_now_ms() AS now_ms) t
 ),false)
$$;

REVOKE ALL ON FUNCTION game_ip_ban_admits(TEXT),game_platform_ip_ban_receipt_immutable(),
 game_platform_ip_ban_result_immutable() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_ip_ban_admits(TEXT) TO oteryn_game_runtime;
REVOKE ALL ON game_platform_ip_ban_configuration,game_platform_ip_ban_state,game_platform_ip_ban_streams,
 game_platform_ip_ban_receipts,game_platform_ip_ban_results,game_platform_ip_ban_conflicts
 FROM PUBLIC,oteryn_game_control;
GRANT SELECT ON game_platform_ip_ban_configuration TO oteryn_game_runtime;
GRANT SELECT,UPDATE ON game_platform_ip_ban_state TO oteryn_game_runtime;
GRANT SELECT,INSERT,UPDATE ON game_platform_ip_ban_streams,game_platform_ip_ban_receipts,
 game_platform_ip_ban_results TO oteryn_game_runtime;
GRANT SELECT,INSERT ON game_platform_ip_ban_conflicts TO oteryn_game_runtime;
GRANT USAGE,SELECT ON SEQUENCE game_platform_ip_ban_results_delivery_position_seq TO oteryn_game_runtime;
