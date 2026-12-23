-- Quest tracks and task boards need committed_character_revision >= 2, and a production writer
-- only replaces them at a higher revision. Fixtures that seed one therefore first move an initial
-- Character ($1) from revision 1 to 2 with the receipt the deferred progression guard expects.
-- A no-op for a Character past revision 1 or without progression state. Run as replica.
WITH advanced AS (
    UPDATE game_character_roots r SET character_revision = 2
     WHERE r.character_id = encode($1,'hex')::uuid AND r.character_revision = 1
       AND EXISTS (SELECT 1 FROM game_character_progression_state s
                    WHERE s.character_id = r.character_id)
    RETURNING r.character_id
), state AS (
    UPDATE game_character_progression_state s SET character_revision = 2
      FROM advanced a
     WHERE s.character_id = a.character_id AND s.character_revision = 1
    RETURNING s.*
)
INSERT INTO game_character_quest_receipts(
    character_id, cause_kind, cause_id, cause_ordinal, transition_key, quest_key, request_binding,
    pinned_content_revision, definition_hash, completes, track_keys, values_before, values_after,
    original_character_revision, committed_character_revision, level_before, level_after,
    experience_before, experience_after, profile_revision, ruleset_revision, content_revision,
    simulation_revision, evidence_revision, declaration_revision, policy_revision,
    reward_revision, committed_at)
SELECT character_id, 'use', game_character_uuid_v7(), 1,
       'oteryn:quest-callback/fixture/advance', 'oteryn:quest/fixture-advance', '\x01'::bytea,
       content_revision, decode(repeat('00', 32), 'hex'), TRUE, '{}', '{}', '{}',
       1, 2, level, level, total_experience, total_experience, profile_revision,
       ruleset_revision, content_revision, simulation_revision, evidence_revision,
       declaration_revision, policy_revision, reward_revision, 0
  FROM state
