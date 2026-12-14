-- Include local refunds waiting for bank headroom alongside Platform work.
CREATE INDEX coin_operation_due ON game_coin_operations(world_id,next_attempt,created_at,operation_id)
 WHERE phase=0 OR (phase=2 AND kind='reserve' AND held_gold>0);
