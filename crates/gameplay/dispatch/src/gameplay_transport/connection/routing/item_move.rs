//! Item move command body; predicate and connection control flow stay in `connection.rs`.
use crate::gameplay_transport::item_use::from_memory::StoredItems;
use crate::gameplay_transport::{PendingCommand, ReceiptOutcome, ReceiptReadFailure, WriteState};

use super::super::super as transport;
use super::super::{
    AdmittedSession, CAPABILITY_CONTAINER_TREE_V1, CAPABILITY_ITEM_EQUIP_DROP_V1,
    CAPABILITY_WORLD_INTERACTION_V1, ContainerViewState, ExactActorRef, FreshAdmissionAuthority,
    ItemMoveOutcome, ItemMoveSelection, ItemMoveStep, SelectedCapabilities, SessionItemView,
    UseCommand, item_move,
};
use super::Dispatch;
use oteryn_protocol_oteryn::{
    ClientCommandView, container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
};

async fn retry_item_move_until(deadline: tokio::time::Instant) -> bool {
    let due = tokio::time::Instant::now() + transport::HOLDER_RETRY_FLOOR;
    if due >= deadline {
        return false;
    }
    tokio::time::sleep_until(due).await;
    tokio::time::Instant::now() < deadline
}

pub(in super::super) async fn replay<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    container_views: &mut Option<ContainerViewState>,
) -> ReceiptOutcome<Dispatch> {
    let Some(view) = item_view.as_mut() else {
        return ReceiptOutcome::not_issued();
    };
    let Some(original) = PendingCommand::from_wire(admitted.game_session_id, command) else {
        return ReceiptOutcome::not_issued();
    };
    let use_command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    let (selection, stack_count) = move_selection(admitted.continuity.selected_capabilities);
    // The named House probe needs a valid move wire. The shared receipt
    // probes use the original command reference, even if decoding fails.
    let named_house = if command.command_type
        == oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
        && item_move::decode_move(command.payload, selection, stack_count).is_ok()
    {
        match probe_house_move(authority, actor, use_command, command.payload, original).await {
            Ok(HouseProbe::NotHouse) => false,
            Ok(HouseProbe::Absent) => true,
            Ok(HouseProbe::Moved) => {
                return ReceiptOutcome::Committed(Dispatch::ItemMove(
                    ItemMoveOutcome::Moved,
                    Vec::new(),
                    None,
                ));
            }
            Ok(HouseProbe::Conflicting(pending)) => return ReceiptOutcome::IssuedUnknown(pending),
            Ok(HouseProbe::ReadFailed) => {
                return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetainedOwner);
            }
            Err(busy) => {
                transport::park_command(busy);
                return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetainedOwner);
            }
        }
    } else {
        false
    };
    if !named_house && authority.moved_from_memory(actor, use_command).await {
        let step = item_move::moved_again(authority, actor, use_command, view).await;
        let dispatch = finish(
            authority,
            actor,
            admitted,
            view,
            container_views,
            original,
            step,
        )
        .await;
        return ReceiptOutcome::Committed(dispatch);
    }
    let deadline = transport::item_command_retry_deadline();
    loop {
        match Box::pin(item_move::replay(
            authority,
            actor,
            use_command,
            view,
            named_house,
        ))
        .await
        {
            Ok(ReceiptOutcome::NotIssued) => return ReceiptOutcome::not_issued(),
            Ok(ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetrySql))
                if retry_item_move_until(deadline).await => {}
            Ok(ReceiptOutcome::ReceiptReadFailed(failure)) => {
                return ReceiptOutcome::ReceiptReadFailed(failure);
            }
            Ok(ReceiptOutcome::IssuedUnknown(pending)) => {
                return ReceiptOutcome::IssuedUnknown(pending);
            }
            Ok(ReceiptOutcome::Committed(step)) => {
                let dispatch = finish(
                    authority,
                    actor,
                    admitted,
                    view,
                    container_views,
                    original,
                    step,
                )
                .await;
                return ReceiptOutcome::Committed(dispatch);
            }
            Err(busy) => {
                transport::park_command(busy);
                return ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
            }
        }
    }
}

pub(in super::super) fn bind_recovery(
    authority: &impl FreshAdmissionAuthority,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> bool {
    authority
        .session_commands()
        .is_none_or(|ledger| ledger.bind_item_move(admitted, command).is_some())
}

fn move_selection(selected_capabilities: SelectedCapabilities) -> (ItemMoveSelection, bool) {
    let selection = ItemMoveSelection {
        equip_drop: selected_capabilities.contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
        container_tree: selected_capabilities.contains(CAPABILITY_CONTAINER_TREE_V1),
        world_interaction: selected_capabilities.contains(CAPABILITY_WORLD_INTERACTION_V1),
        manual_sort: selected_capabilities
            .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1),
    };
    let stack_count = selected_capabilities
        .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1);
    (selection, stack_count)
}

enum HouseProbe {
    NotHouse,
    Absent,
    Moved,
    Conflicting(PendingCommand),
    ReadFailed,
}

async fn probe_house_move(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    wire: &[u8],
    original: PendingCommand,
) -> Result<HouseProbe, transport::HolderBusy> {
    use item_move::LoopMoveReplay;
    Ok(
        match authority
            .committed_house_loop_move(actor, command, wire)
            .await
        {
            Ok(Some(LoopMoveReplay::Moved)) => {
                transport::record_committed();
                HouseProbe::Moved
            }
            Ok(Some(LoopMoveReplay::Conflicting)) => HouseProbe::Conflicting(original),
            Ok(Some(LoopMoveReplay::Absent)) => HouseProbe::Absent,
            Ok(None) => HouseProbe::NotHouse,
            Err(error) => {
                if let Some(busy) = transport::checkout_outcome(&error) {
                    return Err(busy);
                }
                transport::report_checkout_failure(&error);
                HouseProbe::ReadFailed
            }
        },
    )
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    container_views: &mut Option<ContainerViewState>,
    selected_capabilities: SelectedCapabilities,
) -> Dispatch {
    let Some(original) = PendingCommand::from_wire(admitted.game_session_id, command) else {
        return Dispatch::Interrupted(WriteState::not_issued());
    };
    if !bind_recovery(authority, admitted, command) {
        return Dispatch::Interrupted(WriteState::not_issued());
    }
    let (selection, stack_count) = move_selection(selected_capabilities);
    let Ok((intent, count)) = item_move::decode_move(command.payload, selection, stack_count)
    else {
        return Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None);
    };
    let use_command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    // The exact durable House probe precedes handle resolution, trade and live ACL.
    let named_house =
        match probe_house_move(authority, actor, use_command, command.payload, original).await {
            Ok(HouseProbe::NotHouse) => false,
            Ok(HouseProbe::Absent) => true,
            Ok(HouseProbe::Moved) => {
                return Dispatch::ItemMove(ItemMoveOutcome::Moved, Vec::new(), None);
            }
            Ok(HouseProbe::ReadFailed) => {
                return Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::RetainedOwner,
                ));
            }
            Ok(HouseProbe::Conflicting(pending)) => {
                return Dispatch::Interrupted(WriteState::IssuedUnknown(pending));
            }
            Err(busy) => return Dispatch::Retry(busy),
        };
    if !named_house {
        if let Some(view) = item_view.as_mut()
            && let Some(step) = Box::pin(item_move::move_from_memory(
                authority,
                actor,
                use_command,
                selection,
                (&intent, count),
                view,
            ))
            .await
        {
            return finish(
                authority,
                actor,
                admitted,
                view,
                container_views,
                original,
                step,
            )
            .await;
        }
        // The owners read the stored items, so they need what the player was shown before.
        if authority.before_stored_items(*admitted).await == StoredItems::Behind {
            // Nothing ran yet, so the move is repeated once the save is through.
            return Dispatch::Retry(transport::HolderBusy::deadline());
        }
    }
    {
        // ITEM-MOVE-1 (WIRE-0 §5): replay first, then an entry of the open corpse into the
        // main backpack. An unknown outcome ends the connection before the CommandId is
        // sequenced, so the resent command is answered by replay.
        match item_view.as_mut() {
            Some(view) => {
                match authority
                    .player_trade_item_available(actor, use_command, view.resolve(intent.source))
                    .await
                {
                    Some(true) => {}
                    Some(false) => {
                        transport::command_refused(command.command_id, "player_trade");
                        return Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None);
                    }
                    None => {
                        return Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                            ReceiptReadFailure::Unavailable,
                        ));
                    }
                }
                let house_capacity_v2 =
                    selected_capabilities.contains(CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2);
                let house_views = if named_house {
                    container_views.as_ref()
                } else {
                    None
                };
                let retry_deadline = transport::item_command_retry_deadline();
                let mut holder_budget = None;
                let step = loop {
                    let result = Box::pin(item_move::item_move_with_house_capacity(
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
                    ))
                    .await;
                    match result {
                        ItemMoveStep::HolderBusy(busy) => {
                            let Some(root) = authority.item_move_holder_root() else {
                                break ItemMoveStep::HolderBusy(busy);
                            };
                            let budget = holder_budget.get_or_insert_with(|| {
                                transport::AdmissionRetryBudget {
                                    deadline: retry_deadline,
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
                        ItemMoveStep::Deferred
                        | ItemMoveStep::RetryPrecommitSql
                        | ItemMoveStep::RetryReceiptSql
                            if retry_item_move_until(retry_deadline).await => {}
                        _ => break result,
                    }
                };
                return finish(
                    authority,
                    actor,
                    admitted,
                    view,
                    container_views,
                    original,
                    step,
                )
                .await;
            }
            None => Dispatch::Unregistered,
        }
    }
}

async fn finish<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    view: &mut SessionItemView,
    container_views: &mut Option<ContainerViewState>,
    original: PendingCommand,
    step: ItemMoveStep,
) -> Dispatch {
    admitted.continuity.item_view = view.continuity();
    match step {
        ItemMoveStep::Result(outcome, mut deltas) => {
            if let (ItemMoveOutcome::Moved, Some(views)) = (outcome, container_views.as_mut()) {
                deltas.extend(refresh_projection(authority, actor, admitted, views, view).await);
                admitted.continuity.item_view = view.continuity();
            }
            Dispatch::ItemMove(outcome, deltas, None)
        }
        ItemMoveStep::Refused(outcome, detail) => {
            Dispatch::ItemMove(outcome, Vec::new(), Some(detail))
        }
        ItemMoveStep::HolderBusy(busy) => Dispatch::Retry(busy),
        // Let the serve loop read the socket before starting another receipt probe.
        ItemMoveStep::ReceiptHolderBusy(busy) => Dispatch::Retry(busy),
        ItemMoveStep::Deferred | ItemMoveStep::RetryPrecommitSql => {
            Dispatch::Interrupted(WriteState::not_issued())
        }
        ItemMoveStep::RetryReceiptSql | ItemMoveStep::ReceiptUnavailable => Dispatch::Interrupted(
            WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable),
        ),
        ItemMoveStep::IssuedUnknown => Dispatch::Interrupted(WriteState::IssuedUnknown(original)),
    }
}

pub(super) async fn refresh_projection<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    views: &mut ContainerViewState,
    view: &mut SessionItemView,
) -> Option<transport::item_view::ItemViewDelta> {
    match transport::detect_parked_command(transport::container_view::refresh::refresh(
        authority,
        actor,
        Some(*admitted),
        views,
        view,
    ))
    .await
    {
        Ok(Ok(delta)) => delta,
        _ => {
            view.inventory_refresh_pending = true;
            transport::operator_event("event=item_move_projection_failed stage=containers");
            None
        }
    }
}
