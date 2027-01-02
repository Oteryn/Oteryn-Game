//! Explicit generic Rotate, using the Channel item owner and the existing House permissions.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand};
pub use oteryn_gameplay_dispatch_items::gameplay_transport::item_rotate::Target;
use oteryn_protocol_oteryn::item_rotate::UseDisposition as Reply;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

macro_rules! authority_methods {
    () => {
        fn rotate_item(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _target: $crate::gameplay_transport::item_rotate::Target,
            _intent: &[u8],
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::item_rotate::UseDisposition>> {
            async { Some(oteryn_protocol_oteryn::item_rotate::UseDisposition::Rejected) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn rotate_item(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            target: item_rotate::Target,
            intent: &[u8],
        ) -> Option<oteryn_protocol_oteryn::item_rotate::UseDisposition> {
            item_rotate::execute(self, admitted, id, target, intent).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    target: Target,
    intent: &[u8],
) -> Option<Reply> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_rotate::execute(
        &owner.items(),
        admitted,
        id,
        target,
        intent,
    )
    .await
}

pub(super) async fn legacy_map_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    target: &WorldObjectTarget,
) -> Option<Reply> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_rotate::legacy_map_use(
        &owner.items(),
        actor,
        command,
        target,
    )
    .await
}
