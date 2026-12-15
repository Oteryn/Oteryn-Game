-- Character namelocks share the ADM stream, receipt and session fence.
ALTER TABLE game_platform_enforcement_streams
    DROP CONSTRAINT game_platform_enforcement_streams_profile_check,
    ADD CONSTRAINT game_platform_enforcement_streams_profile_check CHECK (
        (profile IN ('MUTE', 'JAIL') AND character_id IS NOT NULL AND expires_at_ms IS NOT NULL
            AND reason_code IS NOT NULL AND policy_revision IS NOT NULL)
        OR (admin_origin AND reason_code IS NULL AND policy_revision IS NULL AND (
            (profile = 'BAN_CHARACTER' AND character_id IS NOT NULL)
            OR (profile = 'BAN_ACCOUNT' AND character_id IS NULL)
            OR (profile = 'NAMELOCK' AND character_id IS NOT NULL AND expires_at_ms IS NULL)
            OR (profile = 'NOTATION' AND expires_at_ms IS NULL)
        ))
    );

CREATE OR REPLACE FUNCTION game_admin_enforcement_fence(p_stream uuid, p_revision bigint, p_account uuid, p_character uuid)
RETURNS text[] LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    WITH changed AS (
        UPDATE public.game_durability_reconnect_sessions s SET security_revoked = true
        WHERE s.account_id = p_account AND (p_character IS NULL OR s.character_id = p_character)
        AND s.session_state IN (1, 2) AND NOT s.security_revoked
        AND EXISTS (
            SELECT FROM public.game_platform_enforcement_streams e
            WHERE e.sanction_stream_id = p_stream AND e.decision_revision = p_revision
              AND e.account_id = p_account AND e.character_id IS NOT DISTINCT FROM p_character
              AND e.admin_origin AND e.state = 'ACTIVE'
              AND e.effective_at_ms <= game_platform_enforcement_now_ms()
              AND (e.expires_at_ms IS NULL OR e.expires_at_ms > game_platform_enforcement_now_ms())
              AND ((e.profile IN ('BAN_CHARACTER', 'NAMELOCK') AND p_character IS NOT NULL)
                   OR (e.profile = 'BAN_ACCOUNT' AND p_character IS NULL))
        )
        RETURNING s.game_session_id
    )
    SELECT COALESCE(array_agg(game_session_id::text ORDER BY game_session_id), '{}') FROM changed
$$;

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
