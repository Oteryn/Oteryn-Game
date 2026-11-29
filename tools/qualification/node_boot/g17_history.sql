-- Insert history for a disposable account before its first real admission.
BEGIN;
SET LOCAL lock_timeout = '5s';
SET CONSTRAINTS ALL IMMEDIATE;

CREATE TEMP TABLE g17_history_input (
    account_id uuid NOT NULL,
    character_id uuid NOT NULL,
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    admitted_at_us bigint NOT NULL,
    ended_at_us bigint NOT NULL
) ON COMMIT DROP;

INSERT INTO g17_history_input
SELECT :'account'::uuid,
       (SELECT character_id FROM game_character_roots
        WHERE account_id = :'account'::uuid AND world_id = :'world'::uuid),
       :'world'::uuid, :'channel'::uuid,
       (extract(epoch FROM history.ended_at)::bigint - 60) * 1000000,
       extract(epoch FROM history.ended_at)::bigint * 1000000
FROM (SELECT date_trunc('second',
    (clock_timestamp() AT TIME ZONE 'UTC') - interval '12 months 1 day'
) AT TIME ZONE 'UTC' AS ended_at) history;

-- The exclusive DDL lock and transaction scope isolate the fixture insert.
-- The normal clock stamp would replace the historical timestamp on insert.
ALTER TABLE game_durability_reconnect_sessions DISABLE TRIGGER game_training_session_clock;
DO $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM game_durability_reconnect_sessions s
        JOIN g17_history_input f USING (account_id)
    ) THEN
        RAISE EXCEPTION 'G17 fixture requires an account with no prior sessions';
    END IF;
END $$;

WITH predecessor AS (
    INSERT INTO game_durability_reconnect_sessions (
        game_session_id, account_id, character_id, world_id,
        runtime_scope_kind, runtime_scope_world_id, runtime_scope_channel_id,
        control_loss_epoch, original_grace_deadline, predecessor_generation,
        character_lease_generation, scope_ownership_generation, current_generation,
        session_state, training_created_at_us
    )
    SELECT '01934f10-7c00-7000-8000-000000000249', account_id, character_id, world_id,
           1, world_id, channel_id, 1, 0, 1, 1, 1, 1, 3, admitted_at_us
    FROM g17_history_input
    RETURNING game_session_id, character_id
)
INSERT INTO game_character_session_ends (game_session_id, character_id, ended_at_us)
SELECT p.game_session_id, p.character_id, f.ended_at_us
FROM predecessor p JOIN g17_history_input f USING (character_id);
ALTER TABLE game_durability_reconnect_sessions ENABLE TRIGGER game_training_session_clock;

SELECT format('FIXTURE g17_history account=%s character=%s world=%s channel=%s predecessor=01934f10-7c00-7000-8000-000000000249 admitted_at_us=%s ended_at_us=%s',
              account_id, character_id, world_id, channel_id, admitted_at_us, ended_at_us) AS evidence
FROM g17_history_input \gset
COMMIT;
\echo :evidence
