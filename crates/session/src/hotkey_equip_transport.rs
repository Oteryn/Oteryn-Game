//! Typed hotkey command exchange through the session sequencing and failure boundary.
use super::*;

impl<S: SessionStream> Session<S> {
    pub async fn equip_item_definition(
        &mut self,
        definition: std::num::NonZeroU32,
    ) -> Result<ItemMoveOutcomeResult, SessionError> {
        let payload = hotkey_equip::TieredRequest {
            request: hotkey_equip::Request { definition },
            // This definition-only helper targets an unforged copy on tiered sessions.
            upgrade_tier: self
                .is_selected(hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1)
                .then_some(0),
        }
        .encode()
        .ok_or(SessionError::Protocol(
            FoundationProtocolError::MalformedFrame,
        ))?;
        let result = self
            .gated_command(
                hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
                hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                &payload,
            )
            .await?;
        // Like command 9, the server can refuse this one before dispatch: behind a busy holder,
        // whose body `gated_command` drops, or over the command rate. That keeps the session.
        let decoded = if result.status == CommandStatus::Rejected && result.payload.is_empty() {
            self.last_refusal_detail = None;
            Ok(ItemMoveOutcomeResult {
                command_id: result.command_id,
                status: result.status,
                outcome: ItemMoveOutcome::Rejected,
                result_server_sequence: result.server_sequence,
            })
        } else {
            self.item_result_payload(&result.payload)
                .and_then(|(payload, detail)| {
                    let outcome =
                        hotkey_equip::decode_reply(payload).map_err(SessionError::ItemView)?;
                    item_movement::check_move_status(result.command_id, result.status, outcome)?;
                    if outcome == ItemMoveOutcome::Moved && detail.is_some() {
                        return Err(SessionError::ItemView(
                            item_view::ItemViewWireError::Malformed,
                        ));
                    }
                    self.last_refusal_detail = detail;
                    Ok(ItemMoveOutcomeResult {
                        command_id: result.command_id,
                        status: result.status,
                        outcome,
                        result_server_sequence: result.server_sequence,
                    })
                })
        };
        self.poison_on_error(decoded)
    }
}
