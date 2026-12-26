//! Bind a native door opening and settle it with its quest transition.
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_door_uses::Receipt;

use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::map::door::KeyDoorOpening;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::Arc;

pub(super) fn settle(
    receipt: &Receipt,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    committed: bool,
) -> Option<()> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_door_uses::settle(
        receipt,
        &owner.quests(),
        committed,
    )
}

pub(super) fn prepare(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
    command: UseCommand,
    key_instance: [u8; 16],
    placement: &[u8],
    opening: KeyDoorOpening,
) -> Result<Option<Arc<Receipt>>, ()> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_door_uses::prepare(
        &owner.quests(),
        fence,
        command,
        key_instance,
        placement,
        opening,
    )
}

pub(super) async fn after_opening(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
    command: UseCommand,
    captured: &Receipt,
) -> UseDisposition {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_door_uses::after_opening(
        &owner.quests(),
        fence,
        command,
        captured,
    )
    .await
}
