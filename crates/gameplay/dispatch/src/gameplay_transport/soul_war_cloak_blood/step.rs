//! Native blood entry uses the same retained Item/HP delivery as Primal pods.
use super::super::ComposedFreshAdmission;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_cloak_blood::step::stage;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn resolve_cloak_blood_steps(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, crate::gameplay_transport::HolderBusy> {
        self.quests().resolve_cloak_blood_steps(permit).await
    }
}
