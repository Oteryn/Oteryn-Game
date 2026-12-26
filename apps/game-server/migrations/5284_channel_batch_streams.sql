-- More save numbers for one Channel or Instance (DUR-02 section 6.1).
--
-- With several write connections a scope sends several saves at once. They have no Character
-- and no item in common, so neither has to wait for the number of the other. Each connection
-- has its own stream of numbers with the rules of game_channel_batches: a number goes up by
-- one, is used once, and the row under its lock settles a save with an unknown result.
--
-- Stream 0 is the row in game_channel_batches with its three functions. They stay as they
-- are, so a process with one write connection, also one of an older version, is served as
-- before. This table has the streams from 1 on.
-- Rollback: a new migration that drops the functions and the table.

CREATE TABLE game_channel_batch_streams (
    -- As in game_channel_batches.
    scope_key BYTEA NOT NULL CHECK (octet_length(scope_key) = 33),
    stream SMALLINT NOT NULL CHECK (stream BETWEEN 1 AND 6),
    ownership_generation NUMERIC(20,0) NOT NULL
        CHECK (ownership_generation BETWEEN 1 AND 18446744073709551615),
    batch_seq BIGINT NOT NULL CHECK (batch_seq >= 0),
    batch_id UUID,
    batch_xact_id xid8,
    saved_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (scope_key, stream),
    CHECK ((batch_seq = 0) = (batch_id IS NULL)),
    CHECK ((batch_id IS NULL) = (batch_xact_id IS NULL))
);

CREATE FUNCTION game_channel_batch_stream_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.scope_key = OLD.scope_key AND NEW.stream = OLD.stream AND (
        (NEW.ownership_generation = OLD.ownership_generation AND NEW.batch_seq = OLD.batch_seq + 1)
        OR (NEW.ownership_generation > OLD.ownership_generation AND NEW.batch_seq = 0)) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'a channel save number only goes up by one' USING ERRCODE = '23514';
END $$;
CREATE TRIGGER game_channel_batch_stream_guard BEFORE UPDATE OR DELETE ON game_channel_batch_streams
    FOR EACH ROW EXECUTE FUNCTION game_channel_batch_stream_guard();
CREATE TRIGGER game_channel_batch_streams_no_truncate BEFORE TRUNCATE ON game_channel_batch_streams
    EXECUTE FUNCTION game_character_reject_truncate();

-- The owner of the scope starts streams 0 to p_streams - 1. The answer has their last saved
-- numbers in this order. It waits for every save that is still on its way.
CREATE FUNCTION game_channel_batch_open_streams(p_scope BYTEA, p_generation NUMERIC, p_streams INTEGER)
RETURNS BIGINT[] LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    v game_channel_batch_streams%ROWTYPE;
    v_last BIGINT[];
BEGIN
    IF p_streams IS NULL OR p_streams NOT BETWEEN 1 AND 7 THEN
        RAISE EXCEPTION 'a scope has 1 to 7 streams of saves' USING ERRCODE = '22023';
    END IF;
    -- Refuses everybody but the current owner.
    v_last := ARRAY[game_channel_batch_open(p_scope, p_generation)];
    FOR v_stream IN 1..p_streams - 1 LOOP
        INSERT INTO game_channel_batch_streams(scope_key, stream, ownership_generation, batch_seq)
            VALUES (p_scope, v_stream, p_generation, 0) ON CONFLICT (scope_key, stream) DO NOTHING;
        SELECT * INTO STRICT v FROM game_channel_batch_streams b
         WHERE b.scope_key = p_scope AND b.stream = v_stream FOR UPDATE;
        IF v.ownership_generation > p_generation THEN
            RAISE EXCEPTION 'a newer owner saves this channel' USING ERRCODE = '23514';
        END IF;
        IF v.ownership_generation < p_generation THEN
            UPDATE game_channel_batch_streams b
               SET ownership_generation = p_generation, batch_seq = 0,
                   batch_id = NULL, batch_xact_id = NULL, saved_at = clock_timestamp()
             WHERE b.scope_key = p_scope AND b.stream = v_stream;
            v.batch_seq := 0;
        END IF;
        v_last := v_last || v.batch_seq;
    END LOOP;
    RETURN v_last;
END $$;

-- As game_channel_batch_read and game_channel_batch_advance, for a stream from 1 on.
CREATE FUNCTION game_channel_batch_stream_read(p_scope BYTEA, p_stream SMALLINT)
RETURNS TABLE(ownership_generation NUMERIC, batch_seq BIGINT, batch_id UUID)
LANGUAGE sql SECURITY DEFINER AS $$
    SELECT b.ownership_generation, b.batch_seq, b.batch_id
      FROM game_channel_batch_streams b
     WHERE b.scope_key = p_scope AND b.stream = p_stream FOR UPDATE
$$;

CREATE FUNCTION game_channel_batch_stream_advance(
    p_scope BYTEA, p_stream SMALLINT, p_generation NUMERIC, p_seq BIGINT, p_batch UUID)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    UPDATE game_channel_batch_streams b SET batch_seq = p_seq, batch_id = p_batch,
           batch_xact_id = pg_current_xact_id(), saved_at = clock_timestamp()
     WHERE b.scope_key = p_scope AND b.stream = p_stream
       AND b.ownership_generation = p_generation AND b.batch_seq = p_seq - 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'this channel save is not the next one' USING ERRCODE = '23514';
    END IF;
END $$;

DO $$
DECLARE v_function TEXT;
BEGIN
    FOREACH v_function IN ARRAY ARRAY[
        'game_channel_batch_stream_guard()',
        'game_channel_batch_open_streams(BYTEA,NUMERIC,INTEGER)',
        'game_channel_batch_stream_read(BYTEA,SMALLINT)',
        'game_channel_batch_stream_advance(BYTEA,SMALLINT,NUMERIC,BIGINT,UUID)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path = pg_catalog, %I, pg_temp', v_function, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', v_function);
    END LOOP;
END $$;
GRANT EXECUTE ON FUNCTION game_channel_batch_open_streams(BYTEA,NUMERIC,INTEGER),
    game_channel_batch_stream_read(BYTEA,SMALLINT),
    game_channel_batch_stream_advance(BYTEA,SMALLINT,NUMERIC,BIGINT,UUID) TO oteryn_game_runtime;
REVOKE ALL ON game_channel_batch_streams FROM PUBLIC;
GRANT SELECT ON game_channel_batch_streams TO oteryn_game_runtime, oteryn_game_control;
