//! Existing world-context codecs exposed at the client session boundary.
pub use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::imbuement;
pub use oteryn_protocol_oteryn::{bed, coin_conversion, fishing, item_look, world_object};

impl<S: crate::SessionStream> crate::Session<S> {
    /// Validate the negotiated Use receipt before returning the raw result to the UI.
    pub async fn world_context_use(
        &mut self,
        payload: &[u8],
    ) -> Result<crate::GatedCommandResult, crate::SessionError> {
        self.ensure_usable()?;
        let result = self
            .send_and_read_result(world_object::COMMAND_TYPE_USE_INTENT, payload)
            .await;
        let result = self.poison_on_error(result)?;
        // A duplicate replay repeats the original result bytes. A busy refusal has no receipt.
        if result.status == crate::CommandStatus::Accepted
            || (result.status == crate::CommandStatus::Rejected
                && !result.payload.is_empty()
                && !result.is_busy())
        {
            let validation = self.decode_use_receipt(&result.payload).map(|_| ());
            // A shrine's accepted object Use returns its negotiated window instead of a receipt.
            let validation = validation.or_else(|error| {
                if result.status == crate::CommandStatus::Accepted
                    && self.is_selected(imbuement::CAPABILITY_IMBUE_V1)
                    && world_object::decode_use_intent(payload).is_ok()
                    && self.is_imbuement_window(&result.payload)
                {
                    Ok(())
                } else {
                    Err(error)
                }
            });
            self.poison_on_error(validation)?;
        }
        Ok(crate::GatedCommandResult {
            command_id: result.command_id,
            status: result.status,
            server_sequence: result.server_sequence,
            payload: result.payload,
        })
    }

    fn is_imbuement_window(&self, payload: &[u8]) -> bool {
        if self.is_selected(imbuement::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1) {
            imbuement::decode_imbuement_reply_with_success(payload)
                .is_ok_and(|(reply, _)| reply.window.is_some())
        } else {
            imbuement::decode_imbuement_reply(payload).is_ok_and(|reply| reply.window.is_some())
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::capability_support::{CLIENT_SUPPORTED_CAPABILITIES, gated_routes};
    #[test]
    fn look_and_bed_are_advertised_and_routed() {
        for (capability, command) in [(28, 30), (11, 31)] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
            assert!(
                gated_routes()
                    .any(|(id, commands, _)| id == capability && commands.contains(&command))
            );
        }
    }
}
