ALTER TABLE game_character_service_deletions
    ADD COLUMN IF NOT EXISTS pending_cancel_issued_at bigint
        CHECK (pending_cancel_issued_at > 0 AND pending_cancel_issued_at <= effective_at),
    ADD COLUMN IF NOT EXISTS pending_cancel_sha256 bytea
        CHECK (octet_length(pending_cancel_sha256) = 32);

CREATE TABLE IF NOT EXISTS game_character_restore_notices (
    recovery_generation numeric(20,0) PRIMARY KEY
        REFERENCES game_character_recovery_admissions(recovery_generation),
    notice text NOT NULL CHECK (octet_length(notice) BETWEEN 1 AND 512),
    platform_recorded boolean NOT NULL DEFAULT false
);
REVOKE ALL ON game_character_restore_notices FROM PUBLIC;
GRANT SELECT (recovery_generation, platform_recorded) ON game_character_restore_notices TO oteryn_game_runtime;
GRANT SELECT ON game_character_restore_notices TO oteryn_game_control;
GRANT INSERT, UPDATE (platform_recorded) ON game_character_restore_notices TO oteryn_game_control;
