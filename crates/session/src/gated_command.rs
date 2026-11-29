//! Optional capability command exchange through the existing command sequencing owner.
use super::*;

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

    /// Write two selected commands before reading their ordered replies.
    /// The observer receives the command index, write/reply phase and command ID.
    pub async fn gated_command_pair(
        &mut self,
        commands: [(u32, u32, &[u8]); 2],
        mut observe: impl FnMut(usize, bool, u64),
    ) -> Result<[GatedCommandResult; 2], SessionError> {
        self.ensure_usable()?;
        for (capability, kind, _) in commands {
            let owned =
                gated_routes().any(|(id, kinds, _)| id == capability && kinds.contains(&kind));
            if !owned
                || !self.is_selected(capability)
                || kind == property_services::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
            {
                return Err(SessionError::CapabilityNotSelected { capability });
            }
        }
        let outcome = async {
            let mut ids = [0; 2];
            for (index, (_, kind, payload)) in commands.into_iter().enumerate() {
                ids[index] = self.write_command(kind, payload).await?;
                observe(index, false, ids[index]);
            }
            let mut replies = Vec::with_capacity(2);
            for (index, id) in ids.into_iter().enumerate() {
                let reply = self.read_command_result(id).await?;
                observe(index, true, id);
                let result = GatedCommandResult {
                    command_id: reply.command_id,
                    status: reply.status,
                    server_sequence: reply.server_sequence,
                    payload: reply.payload,
                };
                appearance_state::validate_result(commands[index].1, &result)?;
                replies.push(result);
            }
            replies
                .try_into()
                .map_err(|_| FoundationProtocolError::PayloadLimitExceeded.into())
        }
        .await;
        self.poison_on_error(outcome)
    }
}
