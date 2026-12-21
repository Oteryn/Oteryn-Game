-- A NULL result means the subject is online or the offline evidence is incomplete.
-- Finalization samples this fence again under the admission and portfolio locks.
CREATE FUNCTION game_character_deletion_offline_fence(subject UUID, owner_id UUID)
RETURNS TEXT LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
    SELECT jsonb_build_array(g.lease_generation, history.game_session_id,
                             history.character_lease_generation, history.current_generation)::text
    FROM game_character_roots r
    LEFT JOIN game_durability_admission_character_guards g USING (character_id)
    LEFT JOIN LATERAL (
        SELECT game_session_id, character_lease_generation, current_generation
        FROM game_durability_reconnect_sessions
        WHERE character_id = r.character_id
        ORDER BY character_lease_generation DESC, game_session_id
        LIMIT 1
    ) history ON true
    WHERE r.character_id = subject AND r.account_id = owner_id
      AND g.holder_game_session_id IS NULL
      AND (
          g.character_id IS NULL
          OR (g.account_id = r.account_id AND g.world_id = r.world_id
              AND (history.game_session_id IS NULL
                   OR g.lease_generation >= history.character_lease_generation))
      )
      AND NOT EXISTS (
          SELECT 1 FROM game_durability_reconnect_sessions
          WHERE character_id = subject AND session_state IN (1, 2)
      )
      AND NOT EXISTS (
          SELECT 1 FROM game_durability_admission_account_guards
          WHERE account_id = owner_id AND presence_character_id = subject
      )
$$;

REVOKE ALL ON FUNCTION game_character_deletion_offline_fence(UUID, UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_character_deletion_offline_fence(UUID, UUID) TO oteryn_game_runtime;
