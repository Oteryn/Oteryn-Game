-- A Podium SET and its original wire result share one COMMIT.
CREATE TABLE IF NOT EXISTS game_house_podium_set_receipts(
 game_session_id UUID NOT NULL,
 command_id NUMERIC(20,0) NOT NULL CHECK(command_id BETWEEN 1 AND 18446744073709551615),
 character_id UUID NOT NULL REFERENCES game_character_roots,
 original_fence BYTEA NOT NULL CHECK(octet_length(original_fence)=57),
 request BYTEA NOT NULL CHECK(octet_length(request) BETWEEN 28 AND 512),
 revision NUMERIC(20,0) NOT NULL CHECK(revision BETWEEN 1 AND 18446744073709551615),
 PRIMARY KEY(game_session_id,command_id)
);
CREATE INDEX IF NOT EXISTS game_house_podium_set_receipts_character
 ON game_house_podium_set_receipts(character_id);
REVOKE ALL ON game_house_podium_set_receipts FROM PUBLIC,oteryn_game_runtime,oteryn_game_control;

CREATE OR REPLACE FUNCTION game_house_podium_set_receipt(
 p_session UUID,p_command NUMERIC,p_character UUID,p_fence BYTEA,p_request BYTEA)
RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE receipt game_house_podium_set_receipts%ROWTYPE;
BEGIN
 -- A successful miss must serialize with the original writer, even on rollback.
 PERFORM pg_advisory_xact_lock(hashtextextended('house-podium-set:'||p_session::text,0));
 SELECT * INTO receipt FROM game_house_podium_set_receipts
  WHERE game_session_id=p_session AND command_id=p_command;
 IF NOT FOUND THEN RETURN NULL; END IF;
 IF (receipt.character_id,receipt.original_fence,receipt.request)
    IS DISTINCT FROM (p_character,p_fence,p_request) THEN
  RAISE EXCEPTION 'PODIUM_RECEIPT_CONFLICT';
 END IF;
 RETURN receipt.revision::text;
END $$;

CREATE OR REPLACE FUNCTION game_house_podium_set_receipted(
 p_session UUID,p_character UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,
 p_node UUID,p_node_revision NUMERIC,p_world UUID,p_house TEXT,p_item UUID,p_kind SMALLINT,
 p_key TEXT,p_variant JSONB,p_expected NUMERIC,p_command NUMERIC,p_fence BYTEA,p_request BYTEA)
RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE revision TEXT;
BEGIN
 PERFORM game_house_podium_fence(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house);
 revision:=game_house_podium_set_receipt(p_session,p_command,p_character,p_fence,p_request);
 IF revision IS NOT NULL THEN RETURN revision; END IF;
 revision:=game_house_podium_set_fenced(p_session,p_character,p_connection,p_lease,p_scope,
  p_node,p_node_revision,p_world,p_house,p_item,p_kind,p_key,p_variant,p_expected)::text;
 INSERT INTO game_house_podium_set_receipts(game_session_id,command_id,character_id,original_fence,request,revision)
  VALUES(p_session,p_command,p_character,p_fence,p_request,revision::numeric);
 RETURN revision;
END $$;

DO $podium_receipts$
DECLARE signature TEXT;
BEGIN
 FOREACH signature IN ARRAY ARRAY[
  'game_house_podium_set_receipt(UUID,NUMERIC,UUID,BYTEA,BYTEA)',
  'game_house_podium_set_receipted(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,UUID,SMALLINT,TEXT,JSONB,NUMERIC,NUMERIC,BYTEA,BYTEA)'
 ] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
  EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime',signature);
 END LOOP;
END $podium_receipts$;
