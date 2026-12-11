-- Gnomelvis starts the soul melody with one source-bound receipt. The existing
-- effects shape still owns the ordinary capacity and array structure checks.
ALTER TABLE game_character_quest_receipts
    ADD CONSTRAINT game_quest_receipt_bigfoot_soul_melody_shape CHECK (
        transition_key <> 'oteryn:quest-npc/bigfoot_s_burden_quest/gnomelvis/musical-start-True'
        OR (
            cause_kind = 'command'
            AND NOT completes
            AND quest_key = 'oteryn:quest.bigfoot_s_burden_quest'
            AND track_keys = ARRAY[
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_status',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone1',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone2',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone3',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone4',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone5',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone6',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/melody_tone7',
                'oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line'
            ]::text[]
            AND values_before[2] < 1
            AND values_before[9] = 19
            AND values_after[1] = 1
            AND values_after[2:8] <@ ARRAY[1,2,3,4]::bigint[]
            AND values_after[9] = 21
        )
    );
