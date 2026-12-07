//! Npc trade command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{
    AdmittedSession, ExactActorRef, FreshAdmissionAuthority, NpcIntentDisposition, NpcTradeStep,
    NpcUpdate, SessionItemView, UseCommand, item_move,
};
use super::Dispatch;
use crate::foundation::{CommandId, CommandRef};
use transport::session_ingress::UseReceipt;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1, NpcTradeSide};
use oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1;

pub(in super::super) fn packed_command(
    selected: &super::super::SelectedCapabilities,
    command: ClientCommandView<'_>,
) -> bool {
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TRADE_INTENT, decode_npc_trade_intent_for,
    };
    command.command_type == COMMAND_TYPE_NPC_TRADE_INTENT
        && selected.command_selected(command.command_type)
        && selected.contains(oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1)
        && decode_npc_trade_intent_for(command.payload, true).is_ok_and(|(_, packed)| packed)
}

/// Preserve the original wire on the ordinal before the packed owner can issue its write.
pub(in super::super) fn retain_packed_trade(
    authority: &impl FreshAdmissionAuthority,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<()> {
    if let Some(ledger) = authority.session_commands() {
        let reference = CommandRef::new(admitted.game_session_id, CommandId::new(command.command_id).ok()?);
        ledger.remember_use_wire(reference, command.payload)?;
        ledger.set_use_receipt(reference, Some(UseReceipt::PackedNpcTrade));
    }
    Some(())
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
) -> Option<Dispatch> {
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    Some({
        // NPC-TRADE-2: a malformed intent is REJECTED. A committed trade answers OK and the
        // inventory delta (domain 9) follows when the session shows items; an unknown outcome
        // ends the connection before the CommandId is sequenced, so the resend replays.
        let options = admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
        );
        let selected = admitted.continuity.selected_capabilities
            .contains(CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1);
        let mut attribute_purchase = false;
        let step = match oteryn_protocol_oteryn::npc_service::decode_npc_trade_intent_for(command.payload, options) {
            Ok((intent, _))
                if intent.quantity > 100
                    && !admitted.continuity.selected_capabilities.contains(501) =>
            {
                NpcTradeStep::Refused(transport::npc_command::NpcTradeRefusal::only(
                    NpcIntentDisposition::Rejected,
                ))
            }
            Ok((intent, packed)) => {
                attribute_purchase = selected && intent.side == NpcTradeSide::Buy;
                if attribute_purchase && item_view.as_ref().is_some_and(SessionItemView::npc_purchase_attribution_full) {
                    // Preserve every already committed ID while the inventory read is busy.
                    return Some(Dispatch::NpcTrade(
                        NpcIntentDisposition::RateLimited,
                        NpcUpdate::default(),
                        Vec::new(),
                    ));
                }
                authority
                    .npc_trade_with_delivery(
                        actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: command.command_id,
                            item_fence: admitted.item_fence,
                        },
                        intent,
                        packed,
                    )
                    .await
            }
            Err(_) => NpcTradeStep::Refused(transport::npc_command::NpcTradeRefusal::only(
                NpcIntentDisposition::Rejected,
            )),
        };
        match step {
            NpcTradeStep::Traded => {
                let mut deltas = Vec::new();
                if let Some(view) = item_view.as_mut() {
                    if attribute_purchase {
                        view.record_npc_purchase(command.command_id);
                    }
                    if let Some(inventory) = item_move::observe_inventory(
                        authority,
                        actor,
                        admitted.game_session_id,
                        view,
                    )
                    .await
                    {
                        let Ok(delta) = view.inventory_committed(inventory) else {
                            return None;
                        };
                        admitted.continuity.item_view = view.continuity();
                        deltas.extend(delta);
                    } else {
                        view.inventory_refresh_pending = true;
                    }
                }
                Dispatch::NpcTrade(NpcIntentDisposition::Ok, NpcUpdate::default(), deltas)
            }
            NpcTradeStep::Refused(refusal) => {
                let supports_details = admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_NPC_PACKED_QUOTES_V1);
                let disposition = match refusal.disposition {
                    NpcIntentDisposition::InsufficientFunds
                    | NpcIntentDisposition::InsufficientCapacity
                        if !supports_details =>
                    {
                        NpcIntentDisposition::Rejected
                    }
                    disposition => disposition,
                };
                Dispatch::NpcTrade(disposition, refusal.update, Vec::new())
            }
            NpcTradeStep::Retryable => {
                let (status, payload) = super::super::serve::packed_trade_rejection();
                Dispatch::Reply(status, payload)
            }
            NpcTradeStep::Unknown => {
                if packed_command(&admitted.continuity.selected_capabilities, command) {
                    transport::record_unresolved();
                }
                return None;
            }
        }
    })
}
