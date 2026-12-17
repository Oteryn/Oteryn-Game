-- An occupied property keeps its original kind until it can transition safely.
CREATE OR REPLACE FUNCTION game_content_record_activation_with_houses(
 p_world UUID,p_channel UUID,p_sequence NUMERIC,p_previous NUMERIC,
 p_server BYTEA,p_client BYTEA,p_frame BYTEA,p_keys TEXT[],p_kinds TEXT[],p_rents BIGINT[]
) RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE replay BOOLEAN;
BEGIN
 -- Issuances are Channel-scoped, but the property rows are World-scoped.
 PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:house-catalogue:'||p_world::text,0));
 SELECT EXISTS(SELECT 1 FROM game_content_activations
  WHERE world_id=p_world AND channel_id=p_channel AND activation_sequence=p_sequence) INTO replay;
 PERFORM game_content_record_activation(p_world,p_channel,p_sequence,p_previous,p_server,p_client,p_frame);
 IF replay AND EXISTS(
  SELECT 1 FROM game_content_activations a
  WHERE a.world_id=p_world AND (
   (a.channel_id=p_channel AND a.activation_sequence>p_sequence)
   OR (a.channel_id<>p_channel AND a.server_artifact_digest<>p_server AND NOT EXISTS(
    SELECT 1 FROM game_content_activations newer WHERE newer.world_id=a.world_id
     AND newer.channel_id=a.channel_id AND newer.activation_sequence>a.activation_sequence))
  )) THEN
  RETURN;
 END IF;

 IF cardinality(p_keys)>1024 OR cardinality(p_keys)<>cardinality(p_kinds)
  OR cardinality(p_keys)<>cardinality(p_rents) THEN
  RAISE EXCEPTION 'Invalid authored house catalogue dimensions' USING ERRCODE='23514';
 END IF;
 WITH registered AS (
  INSERT INTO game_house_properties AS property(world_id,house_key,kind,rent_gold,content_digest)
  SELECT p_world,house_key,kind,rent_gold,p_server
  FROM unnest(p_keys,p_kinds,p_rents) AS authored(house_key,kind,rent_gold)
  ORDER BY house_key
  ON CONFLICT (world_id,house_key) DO UPDATE
  SET kind=EXCLUDED.kind,rent_gold=EXCLUDED.rent_gold,content_digest=EXCLUDED.content_digest
  WHERE (property.kind,property.rent_gold,property.content_digest)
     IS DISTINCT FROM (EXCLUDED.kind,EXCLUDED.rent_gold,EXCLUDED.content_digest)
    AND (property.kind=EXCLUDED.kind OR (property.state=1 AND NOT EXISTS(
     SELECT 1 FROM game_house_auctions a
      WHERE (a.world_id,a.house_key)=(property.world_id,property.house_key)
       AND (NOT a.settled OR EXISTS(
        SELECT 1 FROM game_house_bids b WHERE b.auction_id=a.auction_id AND b.state=1
       ))
    )))
  RETURNING world_id,house_key
 )
 INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref)
 SELECT world_id,house_key,1,game_character_uuid_v7() FROM registered
 ON CONFLICT (world_id,house_key) DO NOTHING;
END $$;
DO $$ BEGIN
 EXECUTE format(
  'ALTER FUNCTION game_content_record_activation_with_houses(uuid,uuid,numeric,numeric,bytea,bytea,bytea,text[],text[],bigint[]) SET search_path=pg_catalog,%I,pg_temp',
  current_schema());
END $$;
