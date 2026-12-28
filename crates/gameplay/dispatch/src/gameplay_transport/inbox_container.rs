use super::ComposedFreshAdmission;
use super::container_view::ContainerObservation;
use crate::durability::item_loop_move::MailInboxRead;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;

pub(super) async fn at_locker(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::inbox_container::at_locker(
        &owner.items(),
        actor,
        fence,
    )
    .await
}

pub(super) async fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    requested: MailInboxRead,
) -> Option<ContainerObservation> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inbox_container::observe(
        &owner.items(),
        actor,
        fence,
        requested,
    )
    .await
}
