-- Tibia Global news 8996 (2026-10-06): Market placement fees are 2.5%,
-- capped at 2,500,000 gold. Existing recorded fees and burns are preserved.
-- https://www.tibia.com/news/?subtopic=newsarchive&id=8996

DO $$
DECLARE
    fee_check NAME;
    burn_check NAME;
BEGIN
    SELECT conname INTO STRICT fee_check
    FROM pg_constraint
    WHERE conrelid = 'game_coin_operations'::regclass
      AND contype = 'c'
      AND conkey = ARRAY[
          (SELECT attnum FROM pg_attribute WHERE attrelid = conrelid AND attname = 'fee')
      ];

    SELECT conname INTO STRICT burn_check
    FROM pg_constraint
    WHERE conrelid = 'game_coin_gold_events'::regclass
      AND contype = 'c'
      AND conkey = ARRAY[
          (SELECT attnum FROM pg_attribute WHERE attrelid = conrelid AND attname = 'burn')
      ];

    EXECUTE format(
        'ALTER TABLE game_coin_operations DROP CONSTRAINT %1$I,
         ADD CONSTRAINT %1$I CHECK (fee BETWEEN 0 AND 2500000)', fee_check);
    EXECUTE format(
        'ALTER TABLE game_coin_gold_events DROP CONSTRAINT %1$I,
         ADD CONSTRAINT %1$I CHECK (burn BETWEEN 0 AND 2500000)', burn_check);
END $$;
