-- Activate the existing Knight shaping pool for the newly bound Ink Sword.
SELECT pg_advisory_xact_lock(hashtextextended(
    'proficiency_shaping:oteryn:proficiency-shaping.tibia.p371', 0
));

SELECT game_proficiency_shaping_activate(candidate.shaping_key, 'shaping-r2', ARRAY['shaping-r1'])
  FROM unnest(ARRAY[
    'oteryn:proficiency-shaping.tibia.p371'
  ]::TEXT[]) AS candidate(shaping_key)
 WHERE NOT EXISTS (
    SELECT 1 FROM game_proficiency_shaping_revisions AS revision
     WHERE revision.shaping_key = candidate.shaping_key
       AND (revision.shaping_revision NOT IN ('shaping-r1', 'shaping-r2')
            OR (revision.shaping_revision = 'shaping-r2' AND revision.active))
 );
