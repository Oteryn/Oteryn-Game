-- Echo Warden Basic scrolls use the filled-scroll receipt from migration 0229.
ALTER TABLE game_item_imbuement_item_records
    DROP CONSTRAINT game_item_imbuement_item_records_check1,
    ADD CONSTRAINT game_item_imbuement_item_records_check1 CHECK (
        (action=1 AND slot IS NOT NULL AND category IS NOT NULL AND imbuement_key IS NOT NULL
         AND imbuement_revision IS NOT NULL AND tier IN (1,2,3) AND cardinality(cleared_slots)=0)
        OR
        (action=2 AND slot IS NULL AND category IS NULL AND imbuement_key IS NULL
         AND imbuement_revision IS NULL AND tier IS NULL AND cardinality(cleared_slots) BETWEEN 1 AND 3)
    );
