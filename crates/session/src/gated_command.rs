//! Optional capability command exchange through the existing command sequencing owner.
use super::*;
use oteryn_protocol_oteryn::highscores_loyalty::{
    CAPABILITY_HIGHSCORES_LOYALTY_V2, LOYALTY_CATEGORY,
};

#[path = "features/0011-world-interaction/protocol.rs"]
pub mod world_context;

#[path = "features/0064-target-move/protocol.rs"]
mod target_move;

impl<S: SessionStream> Session<S> {
    /// Sends a command type owned by `capability` and returns its raw `CommandResult`. Refused
    /// before anything is sent when the capability is not selected or does not own the type.
    pub async fn gated_command(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<GatedCommandResult, SessionError> {
        self.ensure_usable()?;
        let owned = gated_routes()
            .any(|(id, commands, _)| id == capability && commands.contains(&command_type));
        if !owned || !self.is_selected(capability) {
            return Err(SessionError::CapabilityNotSelected { capability });
        }
        let outcome = self.send_and_read_result(command_type, payload).await;
        let result = self.poison_on_error(outcome)?;
        if result.error_code == FoundationProtocolError::SnapshotExpired.code()
            && self.is_selected(CAPABILITY_HIGHSCORES_LOYALTY_V2)
            && is_loyalty_snapshot_query(command_type, payload)
        {
            // The correlated result ends this operation. The next command may use a fresh snapshot.
            return Err(FoundationProtocolError::SnapshotExpired.into());
        }
        let result = GatedCommandResult {
            command_id: result.command_id,
            status: result.status,
            server_sequence: result.server_sequence,
            payload: result.payload,
        };
        self.poison_on_error(appearance_state::validate_result(command_type, &result))?;
        if command_type == property_services::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER {
            let handoff = self.house_handoff(payload, &result).await;
            self.poison_on_error(handoff)?;
        }
        Ok(result)
    }
}

fn is_loyalty_snapshot_query(command_type: u32, payload: &[u8]) -> bool {
    let query = match command_type {
        highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1 => {
            highscores::decode_highscores_query(payload).ok()
        }
        highscores_catalogue::COMMAND_QUERY => highscores_catalogue::decode_query(payload)
            .ok()
            .map(|(query, _)| query),
        _ => None,
    };
    query.is_some_and(|query| query.category == LOYALTY_CATEGORY && query.snapshot_id != 0)
}
