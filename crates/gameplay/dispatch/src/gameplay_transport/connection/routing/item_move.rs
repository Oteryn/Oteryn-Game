//! Item move command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{
    AdmittedSession, CAPABILITY_CONTAINER_TREE_V1, CAPABILITY_ITEM_EQUIP_DROP_V1,
    CAPABILITY_WORLD_INTERACTION_V1, ContainerViewState, ExactActorRef, FreshAdmissionAuthority,
    ItemMoveOutcome, ItemMoveSelection, ItemMoveStep, SelectedCapabilities, SessionItemView,
    UseCommand, item_move,
};
use super::Dispatch;
use transport::session_ingress::{ItemMutationReceipt, UseReceipt};
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    container_views: &mut Option<ContainerViewState>,
    selected_capabilities: SelectedCapabilities,
) -> Option<Dispatch> {
    let reference = crate::foundation::CommandRef::new(
        admitted.game_session_id,
        crate::foundation::CommandId::new(command.command_id).ok()?,
    );
    let selection = ItemMoveSelection {
        equip_drop: selected_capabilities.contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
        container_tree: selected_capabilities.contains(CAPABILITY_CONTAINER_TREE_V1),
        world_interaction: selected_capabilities
            .contains(CAPABILITY_WORLD_INTERACTION_V1),
        manual_sort: selected_capabilities.contains(
            oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1,
        ),
    };
    let stack_count = selected_capabilities
        .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1);
    let Ok((intent, _)) = item_move::decode_move(command.payload, selection, stack_count) else {
        return Some(Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None));
    };
    if let Some(ledger) = authority.session_commands() {
        ledger.remember_use_wire(reference, command.payload)?;
        ledger.set_use_receipt(
            reference,
            Some(UseReceipt::ItemMutation(std::sync::Arc::new(ItemMutationReceipt::Move))),
        );
    }
    let use_command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    // Foundation resolves the retained reservation before routing. The exact
    // durable House probe precedes handle resolution, trade and the live ACL.
    use item_move::LoopMoveReplay;
    let named_house = match authority
        .committed_house_loop_move(actor, use_command, command.payload)
        .await
    {
        Ok(Some(LoopMoveReplay::Moved)) => {
            return Some(Dispatch::ItemMove(ItemMoveOutcome::Moved, Vec::new(), None));
        }
        Ok(Some(LoopMoveReplay::Conflicting)) => return None,
        Ok(Some(LoopMoveReplay::Absent)) => true,
        Ok(None) => false,
        Err(error) => {
            if let Some(busy) = transport::checkout_outcome(&error) {
                if let Some(ledger) = authority.session_commands() {
                    ledger.set_use_receipt(
                        reference,
                        Some(UseReceipt::ItemMutation(std::sync::Arc::new(
                            ItemMutationReceipt::UnissuedMove,
                        ))),
                    );
                }
                return Some(Dispatch::Retry(busy));
            }
            // A failed read cannot establish that the ordinal is unused.
            transport::report_checkout_failure(&error);
            return None;
        }
    };
    Some({
        // ITEM-MOVE-1 (WIRE-0 §5): replay first, then an entry of the open corpse into the
        // main backpack. An unknown outcome ends the connection before the CommandId is
        // sequenced, so the resent command is answered by replay.
        match item_view.as_mut() {
            Some(view) => {
                if !authority
                        .player_trade_item_available(
                            actor,
                            use_command,
                            view.resolve(intent.source),
                        )
                        .await?
                {
                    return Some(Dispatch::ItemMove(
                        ItemMoveOutcome::Rejected,
                        Vec::new(),
                        None,
                    ));
                }
                let house_capacity_v2 = selected_capabilities.contains(
                    oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
                );
                let house_views = if named_house {
                    container_views.as_ref()
                } else {
                    None
                };
                let retry_until = transport::operation_deadline(transport::COMMAND_HOLDER_WINDOW);
                let mut holder_budget = None;
                let step = loop {
                    let result = item_move::item_move_with_house_capacity(
                        authority,
                        actor,
                        use_command,
                        command.payload,
                        selection,
                        stack_count,
                        house_capacity_v2,
                        named_house,
                        house_views,
                        view,
                    )
                    .await;
                    match result {
                        ItemMoveStep::HolderBusy(busy) => {
                            let Some(root) = authority.item_move_holder_root() else {
                                break ItemMoveStep::HolderBusy(busy);
                            };
                            let budget = holder_budget.get_or_insert_with(|| {
                                transport::AdmissionRetryBudget {
                                    deadline: retry_until,
                                    ..transport::AdmissionRetryBudget::for_command(root)
                                }
                            });
                            if !budget
                                .retries_unavailable(transport::AdmissionRefusal::Unavailable)
                                .await
                            {
                                break result;
                            }
                        }
                        ItemMoveStep::Retry if tokio::time::Instant::now() < retry_until => {
                            tokio::time::sleep(transport::HOLDER_RETRY_FLOOR).await;
                        }
                        _ => break result,
                    }
                };
                admitted.continuity.item_view = view.continuity();
                match step {
                    ItemMoveStep::Result(outcome, mut deltas) => {
                        // ITEM-LOOP-1: the open container views show the committed tree.
                        if let (ItemMoveOutcome::Moved, Some(views)) =
                            (outcome, container_views.as_mut())
                        {
                            let refreshed = transport::container_view::refresh::refresh(
                                authority,
                                actor,
                                admitted.item_fence,
                                views,
                                view,
                            )
                            .await;
                            admitted.continuity.item_view = view.continuity();
                            let Ok(delta) = refreshed else {
                                return None;
                            };
                            deltas.extend(delta);
                        }
                        Dispatch::ItemMove(outcome, deltas, None)
                    }
                    ItemMoveStep::Refused(outcome, detail) => {
                        Dispatch::ItemMove(outcome, Vec::new(), Some(detail))
                    }
                    ItemMoveStep::HolderBusy(busy) => Dispatch::Retry(busy),
                    ItemMoveStep::Retry | ItemMoveStep::Disconnect => return None,
                }
            }
            None => Dispatch::Unregistered,
        }
    })
}
