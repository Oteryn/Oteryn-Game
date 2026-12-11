-- The admin agent reads committed projections during delivery reconciliation.
GRANT SELECT (operation_id, request_id, binding, preview, expires_at)
    ON game_admin_disconnect_previews TO oteryn_game_admin_agent;
