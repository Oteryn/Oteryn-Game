//! PROFICIENCY0 §4.3: one retained training receipt for all dirty weapon tracks.

use super::actor_spell::TrainingSave;
#[cfg(test)]
use super::weapon_proficiency::WeaponProficiencyDispatch;
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
#[cfg(test)]
use crate::durability::character_proficiency::{
    CommittedProficiencyChange, DurableProficiencyState, ProficiencyCause, StoredProficiencyTrack,
};
#[cfg(test)]
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{ExactActorRef, GameSessionId};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn save_weapon_proficiency(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> TrainingSave {
        self.progression()
            .save_weapon_proficiency(actor, session, force)
            .await
    }

    pub(super) async fn save_weapon_proficiency_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        self.progression()
            .save_weapon_proficiency_with_budget(actor, session, force, budget)
            .await
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "unit fixtures construct valid durable proficiency states"
)]
#[path = "proficiency_checkpoint_tests.rs"]
mod tests;
