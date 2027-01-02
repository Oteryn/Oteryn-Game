-- One Store offer may hold up to eight Item units (a potion pack over one stack, a bed in two
-- parts). Every unit has its own Platform operation, delivery receipt and Inbox entry.
ALTER TABLE game_store_item_reservations
    ADD COLUMN slots SMALLINT NOT NULL DEFAULT 1 CHECK (slots BETWEEN 1 AND 8);
COMMENT ON COLUMN game_store_item_reservations.slots IS
    'Inbox entries the purchase needs. Delivered units stop counting through game_store_open_operations.';

-- Accepted operations that have neither a delivery receipt nor a restore conflict.
-- NULL when the answer names no operation list; such an answer releases nothing.
CREATE FUNCTION game_store_open_operations(answer BYTEA) RETURNS INTEGER
LANGUAGE plpgsql STABLE STRICT AS $$
DECLARE decision JSONB;
BEGIN
    decision := convert_from(answer,'UTF8')::jsonb;
    IF decision->>'result' IS DISTINCT FROM 'ACCEPTED'
       OR jsonb_typeof(decision->'operation_ids') IS DISTINCT FROM 'array' THEN
        RETURN NULL;
    END IF;
    RETURN (
        SELECT count(*)::integer
        FROM jsonb_array_elements_text(decision->'operation_ids') AS operation(id)
        WHERE NOT EXISTS (SELECT 1 FROM store_delivery_receipts r WHERE r.operation_id=operation.id::uuid)
          AND NOT EXISTS (SELECT 1 FROM game_store_restore_conflicts c WHERE c.operation_id=operation.id::uuid)
    );
EXCEPTION WHEN data_exception THEN
    -- Early journals validated byte length only.
    RETURN NULL;
END $$;
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_store_open_operations(BYTEA) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_store_open_operations(BYTEA) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_store_open_operations(BYTEA) TO oteryn_game_runtime, oteryn_game_control;
