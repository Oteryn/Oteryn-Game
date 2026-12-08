//! Depot command body; predicate and connection control flow stay in `connection.rs`.

use super::super::{
    AdmittedSession, ExactActorRef, FreshAdmissionAuthority, ItemKey, SessionItemView, UseCommand,
};
use super::Dispatch;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::depot::{DepotRecovery, present_page};
use crate::gameplay_transport::session_ingress::{ItemMutationReceipt, UseReceipt};
use oteryn_protocol_oteryn::{ClientCommandView, depot::DepotAction};
use std::sync::Arc;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
) -> Option<Dispatch> {
    Some({
        // Capability 510 admits a deposit's box slot (Manual Sort Mode).
        let manual_sort = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1);
        if let Ok(request) = oteryn_protocol_oteryn::depot::decode_depot_request(
            command.payload,
            admitted.continuity.selected_capabilities.as_slice(),
        ) {
            let intent = request.intent;
            if intent.action != DepotAction::Browse
                && let Some(ledger) = authority.session_commands()
                && let Some(fence) = admitted.item_fence
            {
                ledger.bind_use_receipt(
                    CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(command.command_id).ok()?,
                    ),
                    command.payload,
                    UseReceipt::ItemMutation(Arc::new(ItemMutationReceipt::Depot(
                        DepotRecovery::new(fence, item_view.as_ref()),
                    ))),
                )?;
            }
            let item = match intent.action {
                DepotAction::Deposit(handle) => {
                    item_view.as_ref().and_then(|view| view.resolve(handle))
                }
                DepotAction::WithdrawDisplayed(ordinal) => item_view.as_ref().and_then(|view| {
                    let scope = (intent.town?, intent.box_number, intent.page);
                    if view.depot_selection != Some(scope) {
                        return None;
                    }
                    view.depot_items.iter().find_map(|(shown, item)| {
                        (*shown == ordinal).then_some(ItemKey::Instance(*item))
                    })
                }),
                DepotAction::Withdraw(ordinal) => item_view.as_ref().and_then(|view| {
                    let (town, number) = view.open_depot?;
                    if view.depot_withdraw_needs_browse
                        || intent.town != Some(town)
                        || intent.box_number != number
                    {
                        return None;
                    }
                    view.depot_items.iter().find_map(|(shown, item)| {
                        (*shown == ordinal).then_some(ItemKey::Instance(*item))
                    })
                }),
                _ => None,
            };
            // A new attempt replaces the connection's previous view, including when
            // the owner cannot complete its read. Never retain stale access on `None`.
            let previous_items = item_view
                .as_mut()
                .map(|view| {
                    view.open_depot = None;
                    view.depot_selection = None;
                    std::mem::take(&mut view.depot_items)
                })
                .unwrap_or_default();
            let observation = authority
                .depot_request(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command.command_id,
                        item_fence: admitted.item_fence,
                    },
                    request,
                    item,
                )
                .await?;
            Dispatch::Depot(present_page(
                item_view.as_mut(),
                intent,
                observation,
                manual_sort,
                &previous_items,
            )?)
        } else {
            Dispatch::Unregistered
        }
    })
}
