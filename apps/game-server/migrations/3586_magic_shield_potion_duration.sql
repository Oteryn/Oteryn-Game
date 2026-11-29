-- Enforce the three-minute duration on new receipts and preserve immutable historical receipts.
ALTER TABLE game_item_condition_potion_receipts
    DROP CONSTRAINT game_item_condition_potion_receipts_expires_owner_micros_check,
    ADD CONSTRAINT game_item_condition_potion_receipts_expires_owner_micros_check CHECK (
        expires_owner_micros BETWEEN 0 AND 18446744073709551615
        AND expires_owner_micros = applied_owner_micros + CASE condition_key
            WHEN 'oteryn:item.tibia.i7644' THEN 0
            WHEN 'oteryn:item.tibia.i35563' THEN 180000000
            ELSE 600000000
        END
    ) NOT VALID;
