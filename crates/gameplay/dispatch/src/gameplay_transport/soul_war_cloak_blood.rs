//! Consume actual committed Cloak HP callbacks before the next native AI turn.
use super::{ComposedFreshAdmission, source_death::KillDrainError};
pub(super) mod step;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_cloak_blood_events(&self) -> bool {
        let events = match self.runtime.lock().await.pending_cloak_blood_events(32) {
            Ok(events) => events,
            Err(_) => return false,
        };
        if events.is_empty() {
            return true;
        }
        // Bootstrap through the existing owner before taking its physical lane.
        if !self.ensure_source_map_initialized().await {
            return false;
        }
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        match self.drain_cloak_blood_with_permit(&permit).await {
            Ok(empty) => empty,
            Err(error) => {
                error.report();
                false
            }
        }
    }

    pub(super) async fn drain_cloak_blood_with_permit(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, KillDrainError> {
        self.quests().drain_cloak_blood_with_permit(permit).await
    }
}
