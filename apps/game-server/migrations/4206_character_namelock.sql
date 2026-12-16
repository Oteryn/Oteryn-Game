-- Character namelocks share the ADM stream, receipt and session fence.
-- Migration 4133 already admits admin NAMELOCK rows (with admin_staff_action
-- 'namelock') and fences them in game_admin_enforcement_fence.

CREATE INDEX game_enforcement_active_namelocks
    ON game_platform_enforcement_streams(character_id)
    WHERE profile = 'NAMELOCK' AND state = 'ACTIVE';

CREATE FUNCTION game_enforcement_namelocked(p_character uuid)
RETURNS boolean LANGUAGE sql VOLATILE SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT FROM public.game_platform_enforcement_streams
        WHERE character_id = p_character AND profile = 'NAMELOCK' AND state = 'ACTIVE'
    )
$$;

-- Admission and ADM decisions both take the session relation lock before
-- checking the stream. This also covers a lock applied after grant validation.
CREATE FUNCTION game_enforcement_namelock_admission_guard()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF NEW.session_state IN (1, 2) AND NOT NEW.security_revoked
        AND public.game_enforcement_namelocked(NEW.character_id) THEN
        RAISE EXCEPTION 'admission fenced by character namelock'
            USING ERRCODE = '23514', CONSTRAINT = 'game_enforcement_namelock_admission_guard';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER game_enforcement_namelock_admission_guard BEFORE INSERT
    ON game_durability_reconnect_sessions FOR EACH ROW
    EXECUTE FUNCTION game_enforcement_namelock_admission_guard();
REVOKE ALL ON FUNCTION game_enforcement_namelocked(uuid),
    game_enforcement_namelock_admission_guard() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_enforcement_namelocked(uuid) TO oteryn_game_runtime;

CREATE TABLE game_enforcement_namelock_rename_receipts (
    sanction_stream_id uuid PRIMARY KEY REFERENCES game_platform_enforcement_streams,
    decision_revision bigint NOT NULL CHECK (decision_revision > 0),
    rename_operation_id uuid NOT NULL REFERENCES game_character_service_receipts
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX game_enforcement_namelock_rename_receipts_operation
    ON game_enforcement_namelock_rename_receipts(rename_operation_id);
REVOKE ALL ON game_enforcement_namelock_rename_receipts FROM PUBLIC;
GRANT INSERT ON game_enforcement_namelock_rename_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_enforcement_namelock_rename_receipts TO oteryn_game_control;
