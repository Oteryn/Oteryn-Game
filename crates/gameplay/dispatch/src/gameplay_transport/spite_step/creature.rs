//! Detached consumption of the actual MonsterMap commit's original33949 cohort.
//! The world queue survives every SQL cancellation and owns the same reserved
//! Creature slot; no Player session or fresh movement census participates.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_source_creature_ground_steps(
        &self,
        permit: &SpellLanePermit,
        through_us: u64,
    ) -> Result<(), crate::gameplay_transport::source_death::KillDrainError> {
        self.quests()
            .drain_source_creature_ground_steps(permit, through_us)
            .await
    }

    pub(in crate::gameplay_transport) async fn drain_source_creature_ground_steps_for_pass<
        P: std::any::Any + Send + Sync,
    >(
        &self,
        permit: &SpellLanePermit,
        parent: &Arc<P>,
    ) -> Result<(), crate::gameplay_transport::source_death::KillDrainError> {
        self.quests()
            .drain_source_creature_ground_steps_for_pass(permit, parent)
            .await
    }
}
