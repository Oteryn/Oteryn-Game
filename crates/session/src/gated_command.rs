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
        // The play loop publishes this cached domain after exchanges and on idle.
        // Keep its lists current so replaying the admission snapshot cannot undo
        // an accepted tracker change or restore the other list on a later delta.
        use oteryn_protocol_oteryn::cyclopedia_tracker as tracker;
        if matches!(
            command_type,
            tracker::COMMAND_TYPE_BESTIARY_TRACKER | tracker::COMMAND_TYPE_BOSSTIARY_TRACKER
        ) && matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            if let Some(row) = self
                .gated_snapshots
                .iter_mut()
                .find(|row| row.domain_id == tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER)
                && let Some(update) = tracker::decode_snapshot(&result.payload)
                && let Some((mut bestiary, mut bosstiary)) =
                    tracker::decode_domain_snapshot(&row.payload)
            {
                if update.boss {
                    bosstiary = update;
                } else {
                    bestiary = update;
                }
                if let Some(payload) = tracker::encode_domain_snapshot(&bestiary, &bosstiary) {
                    row.payload = payload;
                }
            }
        }
        Ok(result)
    }
}
