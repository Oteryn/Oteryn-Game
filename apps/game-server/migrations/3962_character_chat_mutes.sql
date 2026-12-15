-- CHAT-0 §6: automatic spam mutes survive a fresh Character session.
CREATE TABLE game_character_chat_mutes (
    character_id UUID PRIMARY KEY REFERENCES game_character_roots(character_id) ON DELETE CASCADE,
    offence_times BIGINT[] NOT NULL CHECK (
        cardinality(offence_times) BETWEEN 1 AND 16
        AND array_position(offence_times,NULL) IS NULL
        AND 0 < ALL(offence_times)
    ),
    muted_until BIGINT NOT NULL CHECK (muted_until > offence_times[cardinality(offence_times)])
);
-- Writes go through the fenced SECURITY DEFINER function below.
REVOKE ALL ON game_character_chat_mutes FROM PUBLIC;
GRANT SELECT ON game_character_chat_mutes TO oteryn_game_runtime;
GRANT SELECT ON game_character_chat_mutes TO oteryn_game_control;

CREATE FUNCTION game_save_character_chat_mute(
    p_character UUID, p_session UUID, p_connection NUMERIC, p_lease NUMERIC,
    p_until BIGINT, p_offences BIGINT[]
) RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    PERFORM 1 FROM game_durability_reconnect_sessions
      WHERE game_session_id=p_session AND character_id=p_character
        AND current_generation=p_connection AND character_lease_generation=p_lease
        AND session_state IN(1,2) FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'chat mute session fence is stale' USING ERRCODE='23514';
    END IF;
    INSERT INTO game_character_chat_mutes AS current_mute(character_id,offence_times,muted_until)
        VALUES(p_character,p_offences,p_until)
    ON CONFLICT(character_id) DO UPDATE
        SET offence_times=EXCLUDED.offence_times,muted_until=EXCLUDED.muted_until
        WHERE current_mute.muted_until < EXCLUDED.muted_until;
END; $$;
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_save_character_chat_mute(UUID,UUID,NUMERIC,NUMERIC,BIGINT,BIGINT[]) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON FUNCTION game_save_character_chat_mute(UUID,UUID,NUMERIC,NUMERIC,BIGINT,BIGINT[]) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_save_character_chat_mute(UUID,UUID,NUMERIC,NUMERIC,BIGINT,BIGINT[]) TO oteryn_game_runtime;
