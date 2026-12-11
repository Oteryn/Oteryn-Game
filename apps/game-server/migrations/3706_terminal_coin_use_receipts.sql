-- An accepted item USE has moved no coins or converter charges until result=1.
-- Once the original session is terminal, its live fence cannot finalize it.
-- Close it as not applied in the release transaction, including offline and reset releases.
CREATE FUNCTION game_close_terminal_coin_use() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    UPDATE public.game_coin_exchange_receipts
    SET result = 2
    WHERE game_session_id = NEW.game_session_id
      AND character_id = NEW.character_id AND world_id = NEW.world_id
      AND item_source IS NOT NULL AND result = 0;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_close_terminal_coin_use() FROM PUBLIC;

CREATE TRIGGER game_close_terminal_coin_use
    AFTER UPDATE OF session_state ON public.game_durability_reconnect_sessions
    FOR EACH ROW WHEN (OLD.session_state IN (1, 2) AND NEW.session_state = 3)
    EXECUTE FUNCTION game_close_terminal_coin_use();

-- Close pending item USE receipts for sessions that were already terminal.
UPDATE public.game_coin_exchange_receipts r
SET result = 2
FROM public.game_durability_reconnect_sessions s
WHERE r.result = 0 AND r.item_source IS NOT NULL
  AND s.game_session_id = r.game_session_id AND s.character_id = r.character_id
  AND s.world_id = r.world_id AND s.session_state = 3;
