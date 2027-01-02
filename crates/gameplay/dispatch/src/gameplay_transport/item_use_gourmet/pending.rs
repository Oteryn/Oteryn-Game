//! A native USE whose outcome is unknown retains its exact prepared successor.
//! The shared pending-spell gate freezes conflicting owner writes until replay.
use super::*;

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::gourmet::pending::PendingUse;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::pending::finish;

pub(in crate::gameplay_transport) async fn resolve(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::pending::resolve(
        &owner.items(),
        actor,
        session,
    )
    .await
}
