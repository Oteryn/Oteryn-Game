-- The first successful reset is free per character. The generation trigger
-- installed by 0785 derives the previous reset revision from immutable receipts.
-- Existing paid receipts keep their original price and still consume the waiver.
CREATE UNIQUE INDEX game_character_charm_first_reset
    ON game_character_charm_receipts (character_id)
    WHERE command_kind = 4 AND reset_generation = 0;

ALTER TABLE game_character_charm_receipts
    DROP CONSTRAINT game_character_charm_receipts_fee_gold_units_check,
    ADD CONSTRAINT game_character_charm_receipts_fee_gold_units_check CHECK (
        fee_gold_units >= 1 OR (
            command_kind = 4 AND reset_generation = 0
            AND fee_gold_units = 0 AND fee_transaction_id IS NULL
        )
    );

-- Retain all existing shape and fee proofs for unlocks, assignments,
-- individual removals and paid resets. Only a zero reset has no burn.
DO $$
DECLARE
    shape text;
    guard text;
    predicate constant text := 'WHERE r.character_id = v_character AND r.command_kind IN (3,4)';
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT shape
      FROM pg_constraint
     WHERE conrelid = 'game_character_charm_receipts'::regclass
       AND conname = 'game_character_charm_receipts_kind_shape';
    ALTER TABLE game_character_charm_receipts
        DROP CONSTRAINT game_character_charm_receipts_kind_shape;
    EXECUTE 'ALTER TABLE game_character_charm_receipts
        ADD CONSTRAINT game_character_charm_receipts_kind_shape CHECK ((' || shape || ')
        OR (command_kind = 4 AND charm_key = ''oteryn:charm.reset_all''
            AND charm_category = 1 AND stage_before IS NULL AND stage_after IS NULL
            AND stage_cost IS NULL AND race_key IS NULL AND reset_generation = 0
            AND fee_transaction_id IS NULL AND fee_gold_units IS NOT DISTINCT FROM 0))';

    guard := pg_get_functiondef('game_character_charm_consistency_guard()'::regprocedure);
    IF strpos(guard, predicate) = 0 THEN
        RAISE EXCEPTION 'Missing charm burn proof';
    END IF;
    EXECUTE replace(guard, predicate, predicate || ' AND r.fee_gold_units > 0');
END $$;

CREATE OR REPLACE FUNCTION game_character_charm_reset_proven() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.command_kind = 4 AND (
        EXISTS (SELECT 1 FROM game_character_charm_unlocks
                 WHERE character_id = NEW.character_id
                   AND committed_character_revision <= NEW.committed_character_revision)
        OR EXISTS (SELECT 1 FROM game_character_charm_assignments
                    WHERE character_id = NEW.character_id
                      AND committed_character_revision <= NEW.committed_character_revision)
        OR NEW.fee_gold_units IS DISTINCT FROM (
            CASE WHEN NEW.reset_generation = 0 THEN 0
                 ELSE (100000 + greatest(NEW.level_before - 100, 0) * 11000)
                    * CASE WHEN EXISTS (SELECT 1 FROM game_character_charm_expansions
                                         WHERE character_id = NEW.character_id)
                           THEN 75 ELSE 100 END / 100
            END
        )
    ) THEN
        RAISE EXCEPTION 'Charm reset must clear projections and pay its exact fee' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
