//! Bounded source timers share the Channel source-owner loop and native carrier.
use super::*;

pub(super) mod shared_trial;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_quest_encounter_deadlines(&self) {
        self.quests().drain_quest_encounter_deadlines().await;
    }
}
