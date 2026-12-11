-- The transition and activation are already the immutable receipts. Bind the
-- original command bytes and fence in the same transaction as the effect.
ALTER TABLE game_item_fluid_transitions
 ADD COLUMN wire_intent BYTEA CHECK(octet_length(wire_intent)<=529),
 ADD COLUMN original_fence BYTEA CHECK(octet_length(original_fence)=57);
ALTER TABLE game_character_concoction_effects
 ADD COLUMN wire_intent BYTEA CHECK(octet_length(wire_intent)<=529),
 ADD COLUMN original_fence BYTEA CHECK(octet_length(original_fence)=57);

CREATE FUNCTION game_consumable_route_receipt(
 p_session UUID,p_command NUMERIC,p_character UUID,p_fence BYTEA,p_command_type BIGINT,p_wire BYTEA)
RETURNS TABLE(kind TEXT) LANGUAGE sql STABLE AS $$
 SELECT DISTINCT CASE WHEN f.character_id=p_character AND p_command_type=2
  AND f.original_fence=p_fence AND f.wire_intent=p_wire AND octet_length(p_wire)>0
  THEN 'use' ELSE 'stale' END
 FROM game_item_fluid_transitions f
 WHERE f.game_session_id=p_session AND f.command_id=p_command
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
