-- The body of an ordinary kill lies in the memory of its Channel, and gets rows only when
-- somebody touches it. Its MINT may then be written minutes after the death. The body still
-- decays, and opens to everybody, at the time that players saw it begin.
--
-- `shown_from_memory` says that the body lay on the Ground since `occurred_at` of its MINT.
-- `materialized_at` is then that time, and never one behind the commit. For every other corpse
-- the trigger of 0013 keeps the time of the commit (D133).
--
-- The runtime has INSERT on the whole receipt (0010), so the column needs no grant. An older
-- binary does not name it and writes false.
-- Rollback: a new migration that puts the clock back into the trigger function. The column may stay.
ALTER TABLE game_item_mint_receipts
    ADD COLUMN shown_from_memory BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE game_item_mint_receipts
    ADD CONSTRAINT game_item_mint_receipts_shown_from_memory_scoped CHECK (
        NOT shown_from_memory OR loot_purpose_key = 'CORPSE_MATERIALIZATION') NOT VALID;
ALTER TABLE game_item_mint_receipts
    VALIDATE CONSTRAINT game_item_mint_receipts_shown_from_memory_scoped;

DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_mint_receipt_materialize_corpse()'::regprocedure);
    clock CONSTANT TEXT := 'floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint';
BEGIN
    IF (length(body) - length(replace(body, clock, ''))) / length(clock) <> 1 THEN
        RAISE EXCEPTION 'the time of a new corpse is taken in another way';
    END IF;
    -- pg_get_functiondef keeps SECURITY DEFINER, the search path and the privileges.
    EXECUTE replace(body, clock,
        'CASE WHEN NEW.shown_from_memory THEN least(NEW.occurred_at, ' || clock || ') ELSE '
        || clock || ' END');
END
$migration$;
