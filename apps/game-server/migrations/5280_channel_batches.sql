-- The save number of one Channel or Instance (DUR-02 section 6.1, design 2.3).
--
-- A background save writes the play of a whole scope in one transaction. Its first
-- write moves this row from number n-1 to n, so two saves of one scope never overlap,
-- a number is used once, and a save with an unknown result is settled by reading the
-- row under its lock: n with the same id is committed, n-1 is not.
--
-- The functions are the only writers. The runtime role cannot insert or change a row,
-- so a transaction id in this table proves that the transaction is a save.
-- Rollback: a new migration that drops the functions and the table.

CREATE TABLE game_channel_batches (
    -- The key of game_runtime_scope_assignments: kind, World, Channel or Instance.
    scope_key BYTEA PRIMARY KEY CHECK (octet_length(scope_key) = 33),
    ownership_generation NUMERIC(20,0) NOT NULL
        CHECK (ownership_generation BETWEEN 1 AND 18446744073709551615),
    batch_seq BIGINT NOT NULL CHECK (batch_seq >= 0),
    batch_id UUID,
    batch_xact_id xid8,
    saved_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK ((batch_seq = 0) = (batch_id IS NULL)),
    CHECK ((batch_id IS NULL) = (batch_xact_id IS NULL))
);

CREATE FUNCTION game_channel_batch_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.scope_key = OLD.scope_key AND (
        (NEW.ownership_generation = OLD.ownership_generation AND NEW.batch_seq = OLD.batch_seq + 1)
        OR (NEW.ownership_generation > OLD.ownership_generation AND NEW.batch_seq = 0)) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'a channel save number only goes up by one' USING ERRCODE = '23514';
END $$;
CREATE TRIGGER game_channel_batch_guard BEFORE UPDATE OR DELETE ON game_channel_batches
    FOR EACH ROW EXECUTE FUNCTION game_channel_batch_guard();
CREATE TRIGGER game_channel_batches_no_truncate BEFORE TRUNCATE ON game_channel_batches
    EXECUTE FUNCTION game_character_reject_truncate();

-- The owner of the scope starts its list. The answer is the last saved number.
-- A second start in the same generation keeps it; a newer generation begins at 0.
CREATE FUNCTION game_channel_batch_open(p_scope BYTEA, p_generation NUMERIC)
RETURNS BIGINT LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE v game_channel_batches%ROWTYPE;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM game_runtime_scope_assignments a
                    WHERE a.scope_key = p_scope AND a.state = 1
                      AND a.ownership_generation = p_generation) THEN
        RAISE EXCEPTION 'a channel save needs the current owner' USING ERRCODE = '23514';
    END IF;
    INSERT INTO game_channel_batches(scope_key, ownership_generation, batch_seq)
        VALUES (p_scope, p_generation, 0) ON CONFLICT (scope_key) DO NOTHING;
    SELECT * INTO STRICT v FROM game_channel_batches b WHERE b.scope_key = p_scope FOR UPDATE;
    IF v.ownership_generation > p_generation THEN
        RAISE EXCEPTION 'a newer owner saves this channel' USING ERRCODE = '23514';
    END IF;
    IF v.ownership_generation < p_generation THEN
        UPDATE game_channel_batches SET ownership_generation = p_generation, batch_seq = 0,
               batch_id = NULL, batch_xact_id = NULL, saved_at = clock_timestamp()
         WHERE scope_key = p_scope;
        RETURN 0;
    END IF;
    RETURN v.batch_seq;
END $$;

-- The row under its lock. The server process of an unanswered COMMIT holds that lock
-- until it ends, so the answer is final.
CREATE FUNCTION game_channel_batch_read(p_scope BYTEA)
RETURNS TABLE(ownership_generation NUMERIC, batch_seq BIGINT, batch_id UUID)
LANGUAGE sql SECURITY DEFINER AS $$
    SELECT b.ownership_generation, b.batch_seq, b.batch_id
      FROM game_channel_batches b WHERE b.scope_key = p_scope FOR UPDATE
$$;

-- The first write of a save. It fails in SQL when the number is not the next one, so
-- an abandoned server process cannot go on to its COMMIT either.
CREATE FUNCTION game_channel_batch_advance(p_scope BYTEA, p_generation NUMERIC, p_seq BIGINT, p_batch UUID)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    UPDATE game_channel_batches b SET batch_seq = p_seq, batch_id = p_batch,
           batch_xact_id = pg_current_xact_id(), saved_at = clock_timestamp()
     WHERE b.scope_key = p_scope AND b.ownership_generation = p_generation
       AND b.batch_seq = p_seq - 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'this channel save is not the next one' USING ERRCODE = '23514';
    END IF;
END $$;

DO $$
DECLARE v_function TEXT;
BEGIN
    FOREACH v_function IN ARRAY ARRAY[
        'game_channel_batch_guard()',
        'game_channel_batch_open(BYTEA,NUMERIC)',
        'game_channel_batch_read(BYTEA)',
        'game_channel_batch_advance(BYTEA,NUMERIC,BIGINT,UUID)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path = pg_catalog, %I, pg_temp', v_function, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', v_function);
    END LOOP;
END $$;
GRANT EXECUTE ON FUNCTION game_channel_batch_open(BYTEA,NUMERIC), game_channel_batch_read(BYTEA),
    game_channel_batch_advance(BYTEA,NUMERIC,BIGINT,UUID) TO oteryn_game_runtime;
REVOKE ALL ON game_channel_batches FROM PUBLIC;
GRANT SELECT ON game_channel_batches TO oteryn_game_runtime, oteryn_game_control;
