-- 3701 could leave a Channel PRESENT behind after custody ended in a House
-- or Activity, including when fresh admission moved the Character to an
-- unbound Channel. Serialize with session and locator writers in
-- placement order so a new session cannot race the repair.
LOCK TABLE game_durability_reconnect_sessions IN EXCLUSIVE MODE;
LOCK TABLE game_recovery_locator_outbox IN EXCLUSIVE MODE;

-- Retain the routing and sender fields for rebinding by the current Channel
-- owner. Even a previously delivered PRESENT needs a new tombstone revision.
-- Skip exhausted revisions because each revision identifies one payload.
UPDATE game_recovery_locator_outbox o
SET present = false,
    locator_revision = o.locator_revision + 1,
    committed_at = statement_timestamp()
WHERE o.present
  AND o.locator_revision < 9007199254740991
  AND NOT EXISTS (
      SELECT 1 FROM game_durability_reconnect_sessions s
      WHERE s.character_id = o.character_id
        AND s.session_state IN (1, 2)
        AND s.runtime_scope_world_id = o.world_id
        AND COALESCE(s.runtime_scope_channel_id, s.origin_channel_id) = o.channel_id
  );
