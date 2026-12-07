-- A future-effective MUTE replacement advances the stream high-water immediately.
-- Preserve the preceding effective window until its own end or the new start.
CREATE TABLE game_platform_enforcement_retained_mutes (
    sanction_stream_id UUID PRIMARY KEY
        REFERENCES game_platform_enforcement_streams(sanction_stream_id) ON DELETE CASCADE,
    decision_revision BIGINT NOT NULL CHECK (decision_revision > 0),
    effective_at_ms BIGINT NOT NULL CHECK (effective_at_ms > 0),
    expires_at_ms BIGINT NOT NULL CHECK (expires_at_ms > effective_at_ms)
);

REVOKE ALL ON game_platform_enforcement_retained_mutes FROM PUBLIC, oteryn_game_control;
GRANT SELECT, INSERT, UPDATE, DELETE ON game_platform_enforcement_retained_mutes TO oteryn_game_runtime;
GRANT SELECT ON game_platform_enforcement_retained_mutes TO oteryn_game_control;
