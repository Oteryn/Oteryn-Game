//! Settles the Prey that a kill was taken without; the waits are in the core part.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn late_prey_is_settled(&self, death: CreatureDeathOccurrenceKey) -> bool {
        self.monsters().late_prey_is_settled(death).await
    }
}
