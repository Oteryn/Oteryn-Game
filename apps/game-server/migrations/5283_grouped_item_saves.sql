-- Many item actions share one physical transaction (channel memory save design 8.3). Two guards
-- counted the actions of a physical transaction. They count for each action from now on.
--
-- 1. Time that worn items lost (0054, 0058). "Every timed shape touches one item" stays: every
--    write has its own UNIQUE transaction_id, so one action writes one checkpoint. Two plain
--    checkpoints (cause 1) of two items may now stand in one transaction. All other causes keep
--    the old rule, also beside a checkpoint, and so does a second write to one item.
-- 2. The permutation of a container (0299). One command has one receipt, by its primary key. The
--    UPDATE trigger looks for the exact old and new ordinal in the receipts of its transaction,
--    and game_item_container_sort_proven checks each receipt against the rows it left. The saver
--    runs the deferred proofs behind every action, so each receipt meets its own rows.
--
-- An older binary writes one action for each transaction and meets no difference.
-- Rollback: a new migration that restores the clause and the constraint, once no transaction
-- holds two receipts.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_timed_state_write_consistency_guard()'::regprocedure);
    needle CONSTANT TEXT := E'FROM game_item_timed_state_writes o\n            WHERE o.created_xact_id = pg_current_xact_id()';
BEGIN
    IF strpos(body, needle) = 0 THEN
        RAISE EXCEPTION 'missing timed single-write proof';
    END IF;
    EXECUTE replace(body, needle, needle
        || E'\n              AND NOT (o.cause = 1 AND NEW.cause = 1 AND o.item_instance_id <> NEW.item_instance_id)');
END
$migration$;

DO $migration$
DECLARE
    single TEXT;
BEGIN
    SELECT conname INTO STRICT single FROM pg_constraint
     WHERE conrelid = 'game_item_container_sort_receipts'::regclass AND contype = 'u'
       AND pg_get_constraintdef(oid) = 'UNIQUE (created_xact_id)';
    EXECUTE format('ALTER TABLE game_item_container_sort_receipts DROP CONSTRAINT %I', single);
END
$migration$;
CREATE INDEX game_item_container_sort_receipts_xact
    ON game_item_container_sort_receipts (created_xact_id);
