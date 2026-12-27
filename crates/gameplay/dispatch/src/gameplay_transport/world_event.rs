//! Server-owned scheduled announcement; the player can observe, never activate it.
use super::ComposedFreshAdmission;
use super::connection::{FreshAdmissionAuthority, UseCommand};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::stall_commit;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::world_event::Reply;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::world_event::STALL_QUERY_COMMIT;
use oteryn_protocol_oteryn::world_event::decode_world_event_query;

pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    command: UseCommand,
    payload: &[u8],
) -> Reply {
    if decode_world_event_query(payload).is_err() {
        return Some(Err(()));
    }
    authority.world_event(command).await
}

pub(super) async fn query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Reply {
    oteryn_gameplay_dispatch_quests::gameplay_transport::world_event::query(
        &owner.quests(),
        command,
    )
    .await
}

pub(super) async fn use_board(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    map: &crate::map::boot::BundleMap,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> Option<super::connection::UseOutcome> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::world_event::use_board(
        &owner.quests(),
        actor,
        command,
        map,
        target,
    )
    .await
}
