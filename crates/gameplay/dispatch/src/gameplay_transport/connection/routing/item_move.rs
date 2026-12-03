//! Item move command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{
    AdmittedSession, CAPABILITY_CONTAINER_TREE_V1, CAPABILITY_ITEM_EQUIP_DROP_V1,
    CAPABILITY_WORLD_INTERACTION_V1, ContainerViewState, ExactActorRef, FreshAdmissionAuthority,
    ItemMoveOutcome, ItemMoveSelection, ItemMoveStep, SelectedCapabilities, SessionItemView,
    UseCommand, item_move,
};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

async fn retry_sql_until(deadline: tokio::time::Instant) -> bool {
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
) -> Result<Option<Dispatch>, ()> {
    let Some(view) = item_view.as_mut() else {
        return Ok(None);
    };
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    let deadline = transport::item_command_retry_deadline();
    loop {
        let Some(step) = item_move::replay(authority, actor, command, view).await else {
            return Ok(None);
        };
        if matches!(step, ItemMoveStep::Retry) && retry_sql_until(deadline).await {
            continue;
        }
        return finish(authority, actor, admitted, view, container_views, step)
            .await
            .map(Some)
            .ok_or(());
    }
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    item_view: &mut Option<SessionItemView>,
    container_views: &mut Option<ContainerViewState>,
    selected_capabilities: SelectedCapabilities,
) -> Option<Dispatch> {
    if let Some(ledger) = authority.session_commands() {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command.command_id).ok()?,
        );
        ledger.remember_use_wire(reference, command.payload)?;
    }
    Some({
        // ITEM-MOVE-1 (WIRE-0 §5): replay first, then an entry of the open corpse into the
        // main backpack. An unknown outcome ends the connection before the CommandId is
        // sequenced, so the resent command is answered by replay.
        match item_view.as_mut() {
            Some(view) => {
                let selection = ItemMoveSelection {
                    equip_drop: selected_capabilities.contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
                    container_tree: selected_capabilities.contains(CAPABILITY_CONTAINER_TREE_V1),
                    world_interaction: selected_capabilities
                        .contains(CAPABILITY_WORLD_INTERACTION_V1),
                    manual_sort: selected_capabilities.contains(
                        oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1,
                    ),
                };
                // Foundation has already classified replay. Observe the reservation before
                // legacy receipt reads can yield to the partner's observation cadence.
                let stack_count = selected_capabilities
                    .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1);
                if let Ok((intent, _)) =
                    item_move::decode_move(command.payload, selection, stack_count)
                    && !authority
                        .player_trade_item_available(
                            actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id: command.command_id,
                                item_fence: admitted.item_fence,
                            },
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
                let sql_retry_until = transport::item_command_retry_deadline();
                let mut holder_budget = None;
                let step = loop {
                    let result = item_move::item_move_with_house_capacity(
                    authority,
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command.command_id,
                        item_fence: admitted.item_fence,
                    },
                    command.payload,
                    selection,
                    stack_count,
                    selected_capabilities.contains(oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2),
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
                                    deadline: sql_retry_until,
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
                        ItemMoveStep::Retry if retry_sql_until(sql_retry_until).await => {}
                        _ => break result,
                    }
                };
<<<<<<< ours
                return finish(authority, actor, admitted, view, container_views, step).await;
||||||| base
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
                    ItemMoveStep::Retry => Dispatch::Retry(transport::HolderBusy),
                    ItemMoveStep::Disconnect => return None,
                }
=======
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
>>>>>>> incoming
            }
            None => Dispatch::Unregistered,
        }
    })
}

async fn finish<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    view: &mut SessionItemView,
    container_views: &mut Option<ContainerViewState>,
    step: ItemMoveStep,
) -> Option<Dispatch> {
    admitted.continuity.item_view = view.continuity();
    Some(match step {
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
        ItemMoveStep::HolderBusy(busy) => {
            transport::park_command(busy);
            return None;
        }
        ItemMoveStep::Retry => return None,
        ItemMoveStep::Disconnect => return None,
    })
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
        admitted.item_fence,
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
