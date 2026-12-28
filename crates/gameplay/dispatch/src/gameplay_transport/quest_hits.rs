//! Deferred native-hit credit uses the same revision and session owners as native kills.
pub(super) mod queue;
use super::ComposedFreshAdmission;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_native_quest_hits(&self) -> bool {
        self.quests().drain_native_quest_hits().await
    }

    pub(super) async fn drain_native_quest_hits_typed(
        &self,
    ) -> Result<bool, crate::durability::HolderBusy> {
        self.quests().drain_native_quest_hits_typed().await
    }
}
