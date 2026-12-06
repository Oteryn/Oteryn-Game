-- Agent-local diagnostic alerts live beside the 0956 control-plane ledger.
-- Acknowledgement admission awaits the atomic ledger owner integration.
CREATE TABLE admin_diagnostic_alerts (
    alert_id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('node_down','lag','disk','backup_age','error_spike')),
    opened_at timestamptz NOT NULL,
    world_id uuid NOT NULL,
    node_id uuid,
    acknowledged_at timestamptz
);
CREATE INDEX admin_diagnostic_alerts_world_page ON admin_diagnostic_alerts(world_id, alert_id);
REVOKE ALL ON admin_diagnostic_alerts FROM PUBLIC, oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT SELECT ON admin_diagnostic_alerts TO oteryn_game_control;
CREATE VIEW admin_read.alerts WITH (security_barrier = true) AS
SELECT alert_id, kind, opened_at, world_id, node_id, acknowledged_at
FROM public.admin_diagnostic_alerts;
REVOKE ALL ON admin_read.alerts FROM PUBLIC;
GRANT SELECT ON admin_read.alerts TO oteryn_game_admin_read;
