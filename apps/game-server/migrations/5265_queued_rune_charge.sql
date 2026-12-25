-- One charge of a carried rune that a cast from the memory of the Channel used up
-- (channel memory save design 8.4). The cast itself stores nothing; this receipt, the
-- custody change and the audit event of the charge commit together, as for food.
-- All prior item-use causes and shapes stay admitted unchanged.
DO $$
DECLARE
    constraint_name TEXT;
    previous_rule TEXT;
BEGIN
    FOREACH constraint_name IN ARRAY ARRAY[
        'game_item_use_records_cause_kind_check', 'game_item_use_cause_shape'
    ] LOOP
        SELECT pg_get_expr(c.conbin, c.conrelid) INTO STRICT previous_rule
          FROM pg_constraint c
         WHERE c.conrelid = 'game_item_use_records'::regclass
           AND c.conname = constraint_name AND c.contype = 'c';
        EXECUTE format(
            'ALTER TABLE game_item_use_records DROP CONSTRAINT %I, ADD CONSTRAINT %I CHECK ((%s) OR (cause_kind = 5265 AND shape = 1))',
            constraint_name, constraint_name, previous_rule
        );
    END LOOP;
END $$;

-- The rune lay in a carried bag on a Channel.
ALTER TABLE game_item_use_records
    ADD CONSTRAINT game_rune_charge_source CHECK (
        cause_kind <> 5265 OR (
            shape = 1 AND source_kind = 1 AND activity_instance_id IS NULL
            AND source_house_key IS NULL AND source_definition_family = 'Item'
        )
    );
