-- A quest-owned pour (the Nomads entrance) writes its fluid transition without a
-- consumable wire or fence: its own quest receipt answers the command. The generic
-- consumable reader leaves those rows to that receipt instead of reporting them
-- stale, so recovery reaches the enclosing quest receipt. 3622 stays unchanged.
CREATE OR REPLACE FUNCTION game_consumable_route_receipt(
 p_session UUID,p_command NUMERIC,p_character UUID,p_fence BYTEA,p_command_type BIGINT,p_wire BYTEA)
RETURNS TABLE(kind TEXT) LANGUAGE sql STABLE AS $$
 SELECT DISTINCT CASE WHEN f.character_id=p_character AND p_command_type=2
  AND f.original_fence=p_fence AND f.wire_intent=p_wire AND octet_length(p_wire)>0
  THEN 'use' ELSE 'stale' END
 FROM game_item_fluid_transitions f
 WHERE f.game_session_id=p_session AND f.command_id=p_command
  AND NOT (f.wire_intent IS NULL AND f.original_fence IS NULL)
 UNION ALL
 SELECT CASE WHEN u.character_id=p_character AND p_command_type=2
  AND e.original_fence=p_fence AND e.wire_intent=p_wire AND octet_length(p_wire)>0
  THEN CASE e.concoction WHEN 'kooldown_aid' THEN 'kooldown_aid' ELSE 'use' END
  ELSE 'stale' END
 FROM game_item_use_records u JOIN game_character_concoction_effects e USING(transaction_id)
 WHERE u.game_session_id=p_session AND u.command_id=p_command
$$;

DO $migration$
DECLARE signature TEXT := 'game_consumable_route_receipt(UUID,NUMERIC,UUID,BYTEA,BIGINT,BYTEA)';
BEGIN
 EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
 EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
 EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime,oteryn_game_control',signature);
END $migration$;
