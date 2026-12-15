//! Browse and seek reuse the connection's container views and their admission window.

use super::super::{
    AdmittedSession, ContainerPlan, ContainerViewState, ExactActorRef, FreshAdmissionAuthority,
    SessionItemView,
};
use super::Dispatch;
use crate::gameplay_transport::{
    WriteState, browse_field::PARK_ON_FENCE_CONTENTION, pending_holder_busy,
};
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::browse_field::decode_browse_field_intent;

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    container_views: &mut Option<ContainerViewState>,
    item_view: &mut Option<SessionItemView>,
) -> Option<Dispatch> {
    let (Some(views), Some(view)) = (container_views.as_mut(), item_view.as_mut()) else {
        return Some(Dispatch::Unregistered);
    };
    let now = tokio::time::Instant::now();
    let mut window = view.continuity().view_commands;
    let before = views.containers();
    let plan = if window.admit(now) {
        decode_browse_field_intent(command.payload)
            .ok()
            .map(|intent| views.plan_browse(intent))
    } else {
        None
    };
    let dispatch = match plan {
        None => Some(Dispatch::Unregistered),
        Some(ContainerPlan::Decided(outcome, delta)) => {
            Some(Dispatch::ContainerView(outcome, delta))
        }
        Some(ContainerPlan::Observe(pending)) => {
            let observation = PARK_ON_FENCE_CONTENTION
                .scope(
                    (),
                    authority.observe_container_with_house_capacity(
                        actor,
                        admitted.item_fence,
                        pending.key(),
                        admitted.continuity.selected_capabilities.contains(
                            oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
                        ),
                    ),
                )
                .await;
            if pending_holder_busy() {
                // The command loop retries this read after the holder turns.
                return Some(Dispatch::Interrupted(WriteState::not_issued()));
            }
            views
                .apply(view, pending, observation)
                .ok()
                .map(|(outcome, delta)| Dispatch::ContainerView(outcome, delta))
        }
    };
    view.admit_view_command(now);
    admitted.continuity.item_view = view.continuity();
    if matches!(dispatch, Some(Dispatch::ContainerView(_, Some(_)))) {
        super::super::super::container_view::refresh::notify_removed_sources(
            authority, *admitted, before, views,
        )?;
    }
    dispatch
}
