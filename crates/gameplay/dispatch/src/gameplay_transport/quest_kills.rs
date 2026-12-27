//! Source personal kill counters ride the existing native death queue and revision slot.
use super::ComposedFreshAdmission;
use super::kill_reward::PendingKillSettlement;
use crate::durability::DurabilityError;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_kills::Recipient;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kills::KILL_FEEDBACK;

pub(super) async fn settle(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
) -> Result<(), DurabilityError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kills::settle(&owner.quests(), entry)
        .await
}

pub(super) async fn resolve_source_party(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
    frozen: &super::grizzly_kills::FrozenGrizzlyDeath,
) -> Result<(), DurabilityError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kills::resolve_source_party(
        &owner.quests(),
        entry,
        frozen,
    )
    .await
}
