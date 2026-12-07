-- Extend the existing Game-owned stream checkpoint. A pre-upgrade checkpoint
-- has a cursor and read time but no per-page acknowledgement evidence.
ALTER TABLE game_platform_stream_cursors
    ADD COLUMN revocation_applied INTEGER,
    ADD COLUMN revocation_replayed INTEGER,
    ADD COLUMN revocation_oldest_effective_at_ms BIGINT,
    ADD CONSTRAINT game_platform_stream_revocation_ack_check CHECK (
        (revocation_applied IS NULL AND revocation_replayed IS NULL
            AND revocation_oldest_effective_at_ms IS NULL)
        OR (stream = 3 AND advanced_at IS NOT NULL
            AND revocation_applied IS NOT NULL AND revocation_replayed IS NOT NULL
            AND revocation_applied BETWEEN 0 AND 500 AND revocation_replayed BETWEEN 0 AND 500
            AND revocation_applied + revocation_replayed <= 500
            AND ((revocation_applied = 0 AND revocation_oldest_effective_at_ms IS NULL)
                OR (revocation_applied > 0 AND revocation_oldest_effective_at_ms IS NOT NULL
                    AND revocation_oldest_effective_at_ms > 0)))
    );
