-- A Character has 100 open offers in the item book and the coin book together (MARKET0-RL-01).
-- Both placement paths call this count after they lock the Character root.
CREATE FUNCTION game_market_open_offers(p_character UUID) RETURNS BIGINT
LANGUAGE sql STABLE SECURITY DEFINER AS $$
 SELECT count(*) FROM (
  SELECT 1 FROM game_market_offers WHERE character_id=p_character AND state=1
  UNION ALL
  SELECT 1 FROM game_coin_market_offers WHERE character_id=p_character AND state IN(0,1,2)
  LIMIT 100) offers
$$;
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    EXECUTE format('ALTER FUNCTION game_market_open_offers(UUID) SET search_path=pg_catalog,%I,pg_temp',current_schema());
    body := pg_get_functiondef('game_market_write(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea)'::regprocedure);
    old := '(SELECT count(*) FROM (SELECT 1 FROM game_market_offers WHERE character_id=c AND game_market_offers.state=1 LIMIT 100) offers)>=100';
    new := 'game_market_open_offers(c)>=100';
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'Market writer has an unknown offer limit';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
REVOKE ALL ON FUNCTION game_market_open_offers(UUID) FROM PUBLIC,oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_market_open_offers(UUID) TO oteryn_game_runtime;
