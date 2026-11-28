-- Keep unjustified kill records for the Cyclopedia's 70-day history window.
CREATE OR REPLACE FUNCTION game_character_pvp_delete_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_TABLE_NAME = 'game_character_unjustified_points' THEN
        IF OLD.committed_at < clock_timestamp() - INTERVAL '1680 hours' THEN
            RETURN OLD;
        END IF;
    ELSIF TG_TABLE_NAME = 'game_character_revenge_marks' THEN
        IF OLD.expires_at <= clock_timestamp() THEN RETURN OLD; END IF;
    ELSE
        IF OLD.last_at < clock_timestamp() - INTERVAL '5 minutes'
           OR EXISTS (SELECT 1 FROM game_character_death_receipts d
                       WHERE d.character_id = OLD.victim_character_id
                         AND d.created_xact_id = pg_current_xact_id()) THEN
            RETURN OLD;
        END IF;
    END IF;
    RAISE EXCEPTION 'an unexpired PvP row is not deleted' USING ERRCODE = '23514';
END;
$$;

DO $$ BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_character_pvp_delete_guard() SET search_path = %I, pg_temp',
        current_schema()
    );
END $$;

REVOKE ALL ON FUNCTION game_character_pvp_delete_guard() FROM PUBLIC;
REVOKE ALL ON game_character_unjustified_points FROM PUBLIC;
GRANT SELECT, DELETE ON game_character_unjustified_points TO oteryn_game_runtime, oteryn_game_control;
