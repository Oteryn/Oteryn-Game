//! PrepareDeath rewards ride the source death cursor ahead of ordinary death work.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::prepare_reward::PrepareReward;

pub(super) async fn execute(
    reward: &PrepareReward,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    action: &PreparedSourceDeathAction,
) -> Result<(), super::KillDrainError> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::prepare_reward::execute(
        reward,
        &owner.monsters(),
        action,
    )
    .await
}
