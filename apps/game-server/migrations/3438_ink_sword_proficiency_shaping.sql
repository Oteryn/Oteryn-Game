-- Activate the existing Knight shaping pool for the newly bound Ink Sword.
SELECT game_proficiency_shaping_activate(shaping_key, 'shaping-r2', ARRAY['shaping-r1'])
  FROM unnest(ARRAY[
    'oteryn:proficiency-shaping.tibia.p371'
  ]::TEXT[]) AS shaping_key;
