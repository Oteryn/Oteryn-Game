//! Literal Soul War World triggers after the canonical physical STEP commits.
use super::paced_movement::PendingStepPublication;
use super::{ComposedFreshAdmission, HolderBusy};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_world::is_reward_gate_cell;

pub(super) async fn committed_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    step: &mut PendingStepPublication,
) -> Result<(), HolderBusy> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_world::committed_step(
        &owner.quests(),
        step,
    )
    .await
}
