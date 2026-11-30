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
        self.gated_command_with_frame(capability, command_type, payload)
            .await
            .map(|(result, _)| result)
    }

    /// Returns the validated reply and its original server envelope bytes.
    pub async fn gated_command_with_frame(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<(GatedCommandResult, Vec<u8>), SessionError> {
        self.gated_command_after_write(capability, command_type, payload, || {})
            .await
    }

    /// Notify the caller once the entire command frame has been sent.
    pub async fn gated_command_after_write(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
        sent: impl FnOnce(),
    ) -> Result<(GatedCommandResult, Vec<u8>), SessionError> {
        self.ensure_usable()?;
        let parameter_cast = capability == actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2
            && command_type == actor_spell_v2::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2;
        let owned = parameter_cast
            || gated_routes()
                .any(|(id, commands, _)| id == capability && commands.contains(&command_type));
        if !owned || !self.is_selected(capability) {
            return Err(SessionError::CapabilityNotSelected { capability });
        }
        let outcome = self
            .send_and_read_result_after_write(command_type, payload, sent)
            .await;
        let result = self.poison_on_error(outcome)?;
        let frame = result.frame;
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
        if parameter_cast {
            let outcome = self.publish_parameter_spell_result(&result);
            self.poison_on_error(outcome)?;
        }
        Ok((result, frame))
    }

    /// Retries only a typed Store Busy refusal, using a fresh command ID each
    /// time and preserving the purchase request bytes for idempotent delivery.
    pub async fn gated_store_purchase(
        &mut self,
        payload: &[u8],
        mut observe: impl FnMut(usize, &GatedCommandResult, &[u8]),
    ) -> Result<(GatedCommandResult, Vec<u8>), SessionError> {
        use oteryn_protocol_oteryn::{COMMAND_BUSY_REFUSAL, store};
        const MAX_ATTEMPTS: usize = 4;
        let mut attempt = 1;
        loop {
            let (reply, frame) = self
                .gated_command_with_frame(
                    store::CAPABILITY_STORE_V1,
                    store::COMMAND_TYPE_STORE_PURCHASE,
                    payload,
                )
                .await?;
            observe(attempt, &reply, &frame);
            if reply.status != CommandStatus::Rejected
                || reply.payload != COMMAND_BUSY_REFUSAL
                || attempt == MAX_ATTEMPTS
            {
                return Ok((reply, frame));
            }
            self.service_liveness(std::time::Duration::from_millis(50))
                .await?;
            attempt += 1;
        }
    }
    fn publish_parameter_spell_result(
        &mut self,
        reply: &GatedCommandResult,
    ) -> Result<(), SessionError> {
        use actor_spell_v2::ParameterSpellCastResult;

        let result = if reply.status == CommandStatus::Rejected && reply.payload.is_empty() {
            ParameterSpellCastResult {
                disposition: SpellCastDisposition::Rejected,
                feedback: None,
                editor: None,
            }
        } else {
            actor_spell_v2::decode_parameter_spell_cast_result(&reply.payload)?
        };
        check_status_pairing(
            reply.command_id,
            reply.status,
            result.disposition == SpellCastDisposition::Rejected,
        )?;
        self.queue_event(SessionEvent::ParameterSpellCast {
            result,
            position: self.world_spatial().actor_position,
        })
    }
}
