-- Cael's extra book uses the carried-XP payment owner and the same clock as
-- his twelve progression hand-ins. Prove the stamp from the committed receipt.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_carried_repeatable_complete(game_quest_reward_sources)'::regprocedure);
    anchors TEXT[] := ARRAY[
        'expected_xp_amount BIGINT; consumed BIGINT;',
        'OR coalesce(p.plan->''state_ops'',''[]''::jsonb)<>''[]''::jsonb',
        'OR r.values_before IS DISTINCT FROM r.values_after
        OR cardinality(r.track_keys)<>jsonb_array_length(p.plan->''storage'')'
    ];
    replacements TEXT[] := ARRAY[
        $declare$expected_xp_amount BIGINT; consumed BIGINT;
        timed_tome BOOLEAN := coalesce(
            p.transition_key='oteryn:quest-reward/l2-cael-tome-13'
            AND p.plan->>'quest'='oteryn:quest.the_new_frontier_quest'
            AND p.plan->>'npc'='oteryn:npc.cael'
            AND p.plan->'experience'='5000'::jsonb
            AND p.plan->'give'='null'::jsonb
            AND p.plan->'take'='[{"item":"oteryn:item.tibia.i10217","count":1}]'::jsonb
            AND p.plan->'storage'='[{"track":"oteryn:quest-progress/quest/u8_54/the_new_frontier/tomeof_knowledge","minimum":12,"maximum":12,"set":12,"preserve":true}]'::jsonb
            AND p.plan->'state_ops'='[{"track":"oteryn:quest-progress/quest/u8_54/the_new_frontier/last_tome_delivery","from":{"kind":"elapsed_at_least","seconds":72000},"effect":{"kind":"set_now"}}]'::jsonb,
            false);$declare$,
        $plan$OR (p.transition_key='oteryn:quest-reward/l2-cael-tome-13' AND NOT timed_tome)
        OR (NOT timed_tome AND coalesce(p.plan->'state_ops','[]'::jsonb)<>'[]'::jsonb)$plan$,
        $receipt$OR (CASE WHEN timed_tome THEN NOT game_quest_reward_effects_valid(
            p.plan,r.track_keys,r.values_before,r.values_after)
        ELSE r.values_before IS DISTINCT FROM r.values_after
            OR cardinality(r.track_keys)<>jsonb_array_length(p.plan->'storage') END)$receipt$
    ];
BEGIN
    FOR i IN 1..cardinality(anchors) LOOP
        IF (length(body)-length(replace(body,anchors[i],'')))/length(anchors[i])<>1 THEN
            RAISE EXCEPTION 'Missing exact carried XP proof anchor % for the tome clock', i;
        END IF;
        body := replace(body,anchors[i],replacements[i]);
    END LOOP;
    EXECUTE body;
END $migration$;

-- Historical receipts predate the clock effect. Seed the missing track once,
-- under the table lock, using the latest committed tome payment as its proof.
ALTER TABLE game_character_quest_tracks
    DISABLE TRIGGER game_character_quest_track_consistent,
    DISABLE TRIGGER game_bazaar_frozen_character;

INSERT INTO game_character_quest_tracks
    (character_id, track_key, quest_key, value, committed_character_revision)
SELECT DISTINCT ON (r.character_id) r.character_id,
       'oteryn:quest-progress/quest/u8_54/the_new_frontier/last_tome_delivery',
       r.quest_key, r.committed_at / 1000, r.committed_character_revision
FROM game_character_quest_receipts r
JOIN game_quest_reward_sources s USING (character_id, cause_id, cause_ordinal, transition_key)
WHERE r.quest_key = 'oteryn:quest.the_new_frontier_quest'
  AND r.transition_key ~ '^oteryn:quest-reward/l2-cael-tome-([1-9]|1[0-3])$'
  AND s.plan->>'npc' = 'oteryn:npc.cael'
  AND s.plan->'take' = '[{"item":"oteryn:item.tibia.i10217","count":1}]'::jsonb
  -- The reconnect copy also includes derived shrine and Primal Menace tracks.
  AND (SELECT count(*) FROM (
      SELECT track_key FROM game_character_quest_tracks WHERE character_id=r.character_id
      UNION
      SELECT 'oteryn:quest-progress/quest/u14_15/the_way_of_the_monk/shrines_count'
      WHERE EXISTS (
          SELECT 1 FROM game_character_quest_tracks WHERE character_id=r.character_id
          AND starts_with(track_key,'oteryn:quest-progress/quest/u15_00/the_way_of_the_monk/main_shrines/')
      )
      UNION
      SELECT unnest(ARRAY['oteryn:quest-progress/storage/47855',
          'oteryn:quest-progress/quest/u12_90/primal_ordeal/bosses/the_primal_menace_killed'])
      WHERE EXISTS (SELECT 1 FROM game_character_primal_hazard_receipts WHERE character_id=r.character_id)
  ) visible_tracks) < 4096
ORDER BY r.character_id, r.committed_character_revision DESC
ON CONFLICT (character_id, track_key) DO NOTHING;

ALTER TABLE game_character_quest_tracks
    ENABLE TRIGGER game_character_quest_track_consistent,
    ENABLE TRIGGER game_bazaar_frozen_character;
