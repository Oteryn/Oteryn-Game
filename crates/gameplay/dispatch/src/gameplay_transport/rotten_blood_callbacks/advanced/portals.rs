//! Retained addEvent work uses the same scoped physical Item owner as Pods.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::portals::Pending;

impl super::super::super::ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(crate) async fn drain_rotten_portal_callbacks(&self) {
        self.quests().drain_rotten_portal_callbacks().await;
    }
    pub(crate) async fn drain_rotten_portal_callback_unit(&self) {
        self.quests().drain_rotten_portal_callback_unit().await;
    }
    pub(in crate::gameplay_transport) async fn resolve_rotten_portal_callbacks(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), crate::gameplay_transport::source_death::KillDrainError> {
        self.quests().resolve_rotten_portal_callbacks(permit).await
    }
}
