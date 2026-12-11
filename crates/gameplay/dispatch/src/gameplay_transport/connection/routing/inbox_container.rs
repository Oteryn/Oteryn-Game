use super::super::{
    AdmittedSession, ContainerViewState, ExactActorRef, FreshAdmissionAuthority, ItemKey,
    SessionItemView,
};
use super::Dispatch;
use crate::gameplay_transport::container_view::PendingOpen;
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    items: &mut Option<SessionItemView>,
    views: &mut Option<ContainerViewState>,
) -> Option<Dispatch> {
    if !command.payload.is_empty()
        || !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::container_tree::CAPABILITY_INBOX_CONTAINER_V1)
    {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let (Some(items), Some(views)) = (items.as_mut(), views.as_mut()) else {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    };
    if !items.admit_view_command(tokio::time::Instant::now()) {
        admitted.continuity.item_view = items.continuity();
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let observation = authority
        .observe_container(actor, admitted.item_fence, ItemKey::Inbox)
        .await;
    let (outcome, delta) = views
        .apply(items, PendingOpen::new_view(ItemKey::Inbox), observation)
        .ok()?;
    admitted.continuity.item_view = items.continuity();
    Some(Dispatch::ContainerView(outcome, delta))
}
