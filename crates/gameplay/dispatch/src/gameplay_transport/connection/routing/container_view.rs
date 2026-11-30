//! Container view command body; predicate and connection control flow stay in `connection.rs`.

use super::super::{
    AdmittedSession, ContainerPlan, ContainerViewState, ExactActorRef, FreshAdmissionAuthority,
    SessionItemView, decode_container_view_intent,
};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, container_tree as wire};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    container_views: &mut Option<ContainerViewState>,
    item_view: &mut Option<SessionItemView>,
) -> Option<Dispatch> {
    Some({
        // BAGS-WIRE-1: non-durable view command. Over BAGS0-RL-04 (10 per second, sliding
        // window) it is REJECTED with an empty payload before decoding, as is a malformed one.
        // The window is per GameSession and travels in the continuity.
        let admitted_rate = match (&*container_views, item_view.as_mut()) {
            (Some(_), Some(view)) => {
                let admitted_rate = view.admit_view_command(tokio::time::Instant::now());
                admitted.continuity.item_view = view.continuity();
                admitted_rate
            }
            _ => false,
        };
        if command.command_type == wire::COMMAND_TYPE_CONTAINER_VIEW_SEEK {
            let (Some(views), Some(items), Some(seek)) = (
                container_views.as_mut().filter(|_| admitted_rate),
                item_view.as_mut(),
                wire::ContainerSeek::decode(command.payload),
            ) else {
                return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
            };
            return seek_page(authority, actor, admitted, views, items, seek).await;
        }
        match (
            container_views.as_mut().filter(|_| admitted_rate),
            item_view.as_mut(),
            decode_container_view_intent(command.payload),
        ) {
            (Some(views), Some(view), Ok(intent)) => {
                let before = views.containers();
                let decided = match views.plan(view, intent) {
                    Ok(ContainerPlan::Decided(outcome, delta)) => Ok((outcome, delta)),
                    Ok(ContainerPlan::Observe(pending)) => {
                        let observation = observe_for_command(authority, actor, *admitted, pending.key()).await;
                        views.apply(view, pending, observation)
                    }
                    Err(error) => Err(error),
                };
                admitted.continuity.item_view = view.continuity();
                let Ok((outcome, delta)) = decided else {
                    return None;
                };
                if delta.is_some() {
                    super::super::super::container_view::refresh::notify_removed_sources(authority, *admitted, before, views)?;
                }
                Dispatch::ContainerView(outcome, delta)
            }
            _ => Dispatch::Unregistered,
        }
    })
}

async fn seek_page<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    views: &mut ContainerViewState,
    item_view: &mut SessionItemView,
    seek: wire::ContainerSeek,
) -> Option<Dispatch> {
    let rejected = || Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    let Some(key) = views.ordinary_page_container(seek.view_id) else {
        return rejected();
    };
    let Some(observation) = observe_for_command(authority, actor, *admitted, key).await
    else {
        return rejected();
    };
    let result = views.apply_page(item_view, seek, observation).ok()?;
    admitted.continuity.item_view = item_view.continuity();
    match result {
        Some((page, delta)) => Some(Dispatch::ContainerPage(page, delta)),
        None => rejected(),
    }
}

/// Retry a detached observation only when its owner reports contention.
pub(super) async fn observe_for_command<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    key: super::super::super::item_view::ItemKey,
) -> Option<super::super::super::container_view::ContainerObservation> {
    use super::super::super::{COMMAND_HOLDER_WINDOW, HOLDER_RETRY_FLOOR};
    use super::super::super::container_view::ContainerObservation;

    let house_capacity = admitted.continuity.selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2);
    let deadline = tokio::time::Instant::now() + COMMAND_HOLDER_WINDOW;
    tokio::time::timeout_at(deadline, async {
        while tokio::time::Instant::now() < deadline {
            match authority
                .observe_container_with_house_capacity(actor, admitted.item_fence, key, house_capacity)
                .await
            {
                Some(ContainerObservation::Retry) => tokio::time::sleep(HOLDER_RETRY_FLOOR).await,
                observed => return observed,
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}
