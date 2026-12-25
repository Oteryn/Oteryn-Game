-- A Channel or Instance may save in up to 63 streams at once (DUR-02 section 6.1).
--
-- A process may have 64 write connections. One is kept for waiting players, and each of the
-- others has a stream of save numbers of its own. Migration 5284 counted with 8 connections.
-- Nothing else changes, so a process that opens up to 7 streams is served as before.
-- Rollback: a new migration with the old bound. It fails while a stream above 6 is stored.

ALTER TABLE game_channel_batch_streams
    DROP CONSTRAINT game_channel_batch_streams_stream_check,
    ADD CONSTRAINT game_channel_batch_streams_stream_check CHECK (stream BETWEEN 1 AND 62);

-- As in 5284 but for the bound.
CREATE OR REPLACE FUNCTION game_channel_batch_open_streams(p_scope BYTEA, p_generation NUMERIC, p_streams INTEGER)
RETURNS BIGINT[] LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    v game_channel_batch_streams%ROWTYPE;
    v_last BIGINT[];
BEGIN
    IF p_streams IS NULL OR p_streams NOT BETWEEN 1 AND 63 THEN
        RAISE EXCEPTION 'a scope has 1 to 63 streams of saves' USING ERRCODE = '22023';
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

-- CREATE OR REPLACE keeps the owner and the grants, but not the settings.
DO $$
BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_channel_batch_open_streams(BYTEA,NUMERIC,INTEGER) SET search_path = pg_catalog, %I, pg_temp',
        current_schema());
END $$;
