//! Retained canonical onMove callbacks and CURRENT-item addEvent continuations.
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::footprints::Pending;

impl super::super::super::ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(crate) async fn drain_rotten_movement_callbacks(&self) {
        self.quests().drain_rotten_movement_callbacks().await;
    }
    pub(crate) async fn drain_rotten_movement_callback_unit(&self) {
        self.quests().drain_rotten_movement_callback_unit().await;
    }
    pub(in crate::gameplay_transport) async fn resolve_rotten_movement_callbacks(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, crate::gameplay_transport::HolderBusy> {
        self.quests()
            .resolve_rotten_movement_callbacks(permit)
            .await
    }
}
