-- Crystal 201189f8 registers tier-1 scrolls for the same item-use action.
-- Preserve receipt shape and the atomic scroll consumption and imbuement trigger.
DO $migration$
DECLARE
    previous_check name;
BEGIN
    IF EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conrelid = 'game_item_imbuement_item_records'::regclass
          AND conname = 'game_item_imbuement_item_records_action_shape'
    ) THEN
        RETURN;
    END IF;

    -- Migration 0229 left the table-level action shape check unnamed.
    SELECT conname INTO STRICT previous_check
    FROM pg_constraint
    WHERE conrelid = 'game_item_imbuement_item_records'::regclass
      AND contype = 'c'
      AND pg_get_constraintdef(oid) LIKE '%cleared_slots%'
      AND pg_get_constraintdef(oid) LIKE '%imbuement_revision%';

    EXECUTE format(
        'ALTER TABLE game_item_imbuement_item_records DROP CONSTRAINT %I', previous_check
    );

    ALTER TABLE game_item_imbuement_item_records
        ADD CONSTRAINT game_item_imbuement_item_records_action_shape CHECK (
            (action = 1 AND slot IS NOT NULL AND category IS NOT NULL
                AND imbuement_key IS NOT NULL AND imbuement_revision IS NOT NULL
                AND tier IN (1, 2, 3) AND cardinality(cleared_slots) = 0)
            OR (action = 2 AND slot IS NULL AND category IS NULL
                AND imbuement_key IS NULL AND imbuement_revision IS NULL AND tier IS NULL
                AND cardinality(cleared_slots) BETWEEN 1 AND 3)
        );
END
$migration$;
