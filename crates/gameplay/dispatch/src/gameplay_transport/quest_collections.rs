//! Native inventory moves and reward MINTs drive read-only imported COLLECT predicates.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::foundation::ExactActorRef;
use std::sync::Arc;

use crate::durability::DurabilityError;
use crate::durability::quest_state::collect_outcome::{CollectProbe, RecoverableCollectReceipt};

pub(super) async fn after_reward(owner: &ComposedFreshAdmission<'_, '_, '_>, command: UseCommand) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::after_reward(
        &owner.quests(),
        command,
    )
    .await;
}

pub(super) fn collect_probe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: &UseCommand,
) -> Option<Arc<CollectProbe>> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::collect_probe(
        &owner.quests(),
        command,
    )
}

pub(super) fn carries_a_collection(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    carried: &crate::durability::item_use::ItemUseInventory,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::carries_a_collection(
        &owner.quests(),
        carried,
    )
}

pub(super) async fn finish_replayed_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    receipt: RecoverableCollectReceipt,
    park_on_busy: bool,
) -> Result<(), DurabilityError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::finish_replayed_move(
        &owner.quests(),
        actor,
        command,
        receipt,
        park_on_busy,
    )
    .await
}

pub(super) async fn after_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::after_move(
        &owner.quests(),
        actor,
        command,
    )
    .await
}

#[cfg(test)]
pub(super) async fn after_inventory_change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    park_on_busy: bool,
) -> Result<(), DurabilityError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::after_inventory_change(
        &owner.quests(),
        command,
        park_on_busy,
    )
    .await
}

pub(super) async fn settle_owed_collects(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_collections::settle_owed_collects(
        &owner.quests(),
        session,
    )
    .await
}
