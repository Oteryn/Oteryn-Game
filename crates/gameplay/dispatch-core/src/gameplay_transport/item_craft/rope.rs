//! Carried rope climbs a rope spot or pulls through a resolved open hole.

use crate::gameplay_transport::connection::UseCommand;

/// Crystal 201189f8 Secret Agent tools try rope before shovel, pick and machete.
pub fn secret_agent_rope(key: &str) -> bool {
    oteryn_gameplay_items::secret_agent::jammed_successor(key).is_some()
}

pub fn agent_tool_jams(command: UseCommand, key: &str, tool: [u8; 16]) -> bool {
    secret_agent_rope(key)
        && oteryn_gameplay_items::secret_agent::jams(
            *command.game_session_id.as_bytes(),
            command.command_id,
            tool,
        )
}
