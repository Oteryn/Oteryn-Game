//! Npc shop command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{
    AdmittedSession, ExactActorRef, FreshAdmissionAuthority, NpcIntentDisposition, NpcUpdate,
    SessionItemView, UseCommand, item_move,
};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::npc_shop::{self as wire, decode_npc_shop_intent_for, encode_npc_shop_result};
use transport::npc_shop::NpcShopStep;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
) -> Option<Dispatch> {
    if command.payload.first() == Some(&wire::SHOP_RECEIPT_QUERY_TAG)
        && admitted.continuity.selected_capabilities.contains(wire::CAPABILITY_NPC_SHOP_RECEIPT_V1)
    {
        let reply = match wire::decode_receipt_query(command.payload) {
            Some(key) => authority.npc_shop_receipt(*admitted, key).await,
            None => None,
        };
        return Some(match reply {
            Some(reply) => Dispatch::Reply(CommandStatus::Accepted, reply.encode()),
            None => Dispatch::Reply(CommandStatus::Rejected, Vec::new()),
        });
    }
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    Some({
        // NPC-TRADE-SELLALL-1: a malformed intent is REJECTED. LOOK answers the text alone; a
        // committed sell-all answers OK with its units and gold, then the inventory delta
        // (domain 9) when the session shows items; an unknown outcome ends the connection before
        // the CommandId is sequenced, so the resend replays.
        let options = admitted.continuity.selected_capabilities.contains(
            oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
        );
        let step = match decode_npc_shop_intent_for(command.payload, options) {
            Ok((intent, include_equipped)) => {
                authority
                    .npc_shop_with_scope(
                        actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: command.command_id,
                            item_fence: admitted.item_fence,
                        },
                        intent,
                        include_equipped,
                    )
                    .await
            }
            Err(_) => NpcShopStep::rejected(),
        };
        let payload = encode_npc_shop_result(&step.result()).ok()?;
        match step {
            NpcShopStep::Looked(_) => {
                Dispatch::NpcShop(CommandStatus::Accepted, payload, NpcUpdate::default(), Vec::new())
            }
            NpcShopStep::Sold { .. } => {
                let mut deltas = Vec::new();
                if let Some(view) = item_view.as_mut() {
                    let inventory = transport::without_command_parking(item_move::observe_inventory(
                        authority, actor, admitted.game_session_id, view,
                    )).await;
                    if let Some(inventory) = inventory
                        && let Ok(delta) = view.inventory_committed(inventory)
                    {
                        admitted.continuity.item_view = view.continuity();
                        deltas.extend(delta);
                    } else {
                        view.inventory_refresh_pending = true;
                    }
                }
                Dispatch::NpcShop(CommandStatus::Accepted, payload, NpcUpdate::default(), deltas)
            }
            NpcShopStep::Refused(refusal) => Dispatch::NpcShop(
                if refusal.disposition == NpcIntentDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                payload,
                refusal.update,
                Vec::new(),
            ),
            NpcShopStep::Unknown => return None,
        }
    })
}
