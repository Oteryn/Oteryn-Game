-- 3701 could leave a Channel PRESENT behind when a Character lost custody
-- in a House or Activity. Serialize with session and locator writers in
-- placement order so a new session cannot race the repair.
LOCK TABLE game_durability_reconnect_sessions IN EXCLUSIVE MODE;
LOCK TABLE game_recovery_locator_outbox IN EXCLUSIVE MODE;

-- Retain the routing and sender fields for rebinding by the current Channel
-- owner. Even a previously delivered PRESENT needs a new tombstone revision.
UPDATE game_recovery_locator_outbox o
SET present = false,
    locator_revision = o.locator_revision + 1,
    committed_at = statement_timestamp()
WHERE o.present
  AND NOT EXISTS (
      SELECT 1 FROM game_durability_reconnect_sessions s
      WHERE s.character_id = o.character_id AND s.session_state IN (1, 2)
  );
