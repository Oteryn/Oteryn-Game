//! Native tool USE and exact replay observe their existing committed receipt.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::foundation::ExactActorRef;

pub(super) async fn after_tool(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_terrain_uses::after_tool(
        &owner.quests(),
        actor,
        command,
    )
    .await
}
