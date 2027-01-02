//! The three loaded Rotten mechanics handlers share the canonical death cursor.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::rotten::RottenDeathAction;

pub(super) async fn execute(
    rotten: &RottenDeathAction,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    action: &PreparedSourceDeathAction,
) -> Result<(), super::KillDrainError> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::rotten::execute(
        rotten,
        &owner.monsters(),
        action,
    )
    .await
}
