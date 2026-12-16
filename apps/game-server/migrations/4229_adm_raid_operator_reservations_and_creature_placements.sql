-- ADM-G13 deferred raid scheduling and Channel creature placement.
-- Ported from the adm-g13 branch migration 3658 (lines past the topology
-- lock function, which staging already carries as 4134).

-- A reservation and the parent ADM receipt are one transaction. The native
-- scheduler and ADM trigger use the same World lock before observing this row.
CREATE TABLE game_raid_operator_reservations (
    schedule_id uuid PRIMARY KEY REFERENCES admin_effect_jobs(job_id),
    stage_id uuid NOT NULL UNIQUE REFERENCES admin_effect_job_stages(stage_id),
    world_id uuid NOT NULL,
    raid_key text NOT NULL,
    reset_epoch numeric(20,0) NOT NULL CHECK (reset_epoch > 0),
    not_before_ms bigint NOT NULL CHECK (not_before_ms > 0),
    deadline_ms bigint NOT NULL CHECK (deadline_ms > not_before_ms),
    selected_revisions jsonb NOT NULL,
    settled boolean NOT NULL DEFAULT false
);
CREATE INDEX game_raid_operator_pending_world ON game_raid_operator_reservations
    (world_id, reset_epoch, deadline_ms, not_before_ms) WHERE NOT settled;
REVOKE ALL ON game_raid_operator_reservations FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE (settled) ON game_raid_operator_reservations TO oteryn_game_runtime;
GRANT SELECT ON game_raid_operator_reservations TO oteryn_game_control;

-- Offer only work with an independently provisioned decision for the current
-- Game control owner. The executor still checks the decision under its effect
-- locks using the shared stage-begin API.
CREATE FUNCTION game_raid_operator_due(p_world uuid)
RETURNS TABLE(
    schedule_id text, stage_id text, raid_key text, reset_epoch text,
    selected_revisions jsonb, revision bigint, agent_id text, owner_epoch bigint
)
LANGUAGE sql SECURITY DEFINER AS $$
    SELECT r.schedule_id::text, r.stage_id::text, r.raid_key, r.reset_epoch::text,
           r.selected_revisions, d.revision, d.agent_id, d.owner_epoch
    FROM game_raid_operator_reservations r
    JOIN admin_effect_commands c ON c.operation_id = r.schedule_id
    JOIN admin_effect_owners o ON o.route = c.route
    JOIN admin_effect_stage_decisions d ON d.stage_id = r.stage_id
        AND d.agent_id = o.agent_id AND d.owner_epoch = o.owner_epoch
    WHERE r.world_id = p_world AND NOT r.settled AND d.state = 'pending'
      AND r.not_before_ms <= floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint
    ORDER BY r.not_before_ms, r.schedule_id
    LIMIT 1
$$;
DO $$ BEGIN
    EXECUTE format(
        'ALTER FUNCTION game_raid_operator_due(uuid) SET search_path=pg_catalog,%I,pg_temp',
        current_schema());
END $$;
REVOKE ALL ON FUNCTION game_raid_operator_due(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_raid_operator_due(uuid) TO oteryn_game_runtime;

-- The current Channel's prepared placements and the authoritative ADM receipt
-- use one transaction. Pending actors stay invisible until this record exists.
CREATE TABLE game_adm_creature_placements (
    spawn_id uuid PRIMARY KEY REFERENCES admin_effect_commands(operation_id),
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL CHECK (channel_id <> world_id),
    generation numeric(20,0) NOT NULL CHECK (generation > 0),
    creature_key text NOT NULL,
    positions jsonb NOT NULL CHECK (jsonb_typeof(positions) = 'array'
        AND jsonb_array_length(positions) BETWEEN 1 AND 16)
);
REVOKE ALL ON game_adm_creature_placements FROM PUBLIC;
GRANT SELECT, INSERT ON game_adm_creature_placements TO oteryn_game_runtime;
GRANT SELECT ON game_adm_creature_placements TO oteryn_game_control;
