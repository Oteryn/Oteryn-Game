-- The moment of an action that the player was answered before its save (channel memory save
-- design 8.4). A worn item runs out from the moment it was put on, and the save of that move may
-- come seconds later. The saver gives the moment. A move without one is as old as its commit, as
-- before: that is what the ordinary transaction and a node of an older binary write.
ALTER TABLE game_character_equipment_receipts
    ADD COLUMN IF NOT EXISTS moved_at_unix_ms BIGINT;

CREATE INDEX IF NOT EXISTS game_character_equipment_receipt_moments
    ON game_character_equipment_receipts (character_id, moved_at_unix_ms)
    WHERE moved_at_unix_ms IS NOT NULL;

-- A moment lies in the last 90 seconds. An unsaved change ends its session after 60 seconds, and
-- the last attempt of its save is over before 90. Nothing goes behind what is recorded already.
CREATE OR REPLACE FUNCTION game_action_moment_allowed(p_moment_ms BIGINT, p_last_ms BIGINT)
RETURNS BOOLEAN LANGUAGE sql VOLATILE AS $$
    SELECT p_moment_ms <= now_ms AND p_moment_ms >= now_ms - 90000
       AND p_moment_ms >= COALESCE(p_last_ms, p_moment_ms)
      FROM (SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint AS now_ms) clock
$$;

-- The caller has locked the root of the Character, so no other move of its gear comes between.
CREATE OR REPLACE FUNCTION game_equipment_moment_guard()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF NOT game_action_moment_allowed(NEW.moved_at_unix_ms, (
        SELECT max(r.moved_at_unix_ms) FROM game_character_equipment_receipts r
         WHERE r.character_id = NEW.character_id AND r.moved_at_unix_ms IS NOT NULL
    )) THEN
        RAISE EXCEPTION 'the moment of this equipment move is not allowed' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END
$$;

DROP TRIGGER IF EXISTS game_equipment_moment_allowed ON game_character_equipment_receipts;
CREATE TRIGGER game_equipment_moment_allowed
    BEFORE INSERT ON game_character_equipment_receipts
    FOR EACH ROW WHEN (NEW.moved_at_unix_ms IS NOT NULL)
    EXECUTE FUNCTION game_equipment_moment_guard();

DO $$
DECLARE
    proc TEXT;
BEGIN
    FOREACH proc IN ARRAY ARRAY[
        'game_action_moment_allowed(BIGINT, BIGINT)', 'game_equipment_moment_guard()'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp', proc, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', proc);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime', proc);
    END LOOP;
END $$;
