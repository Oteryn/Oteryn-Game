//! Skill tries, paid mana and hunting stamina in the list of the Channel. They are recorded in the
//! moment in which memory counts them as banked, so no cast, hit or step waits for their commit.
//!
//! The writers that commit by themselves (`training_save`, `hunting_stamina`) stay for everything
//! the list cannot carry: a Channel without a list, a House, a running exercise weapon, stamina
//! that grows, and stamina that falls while no try and no mana waits. They write nothing while an
//! entry of the same session is unsaved, because the stored values are behind memory then. For the
//! same reason a cast writes no build of its own once the list has taken the training of its
//! caster: it banks its mana, and a level that it reaches is recorded here.
use super::actor_spell::TrainingSave;
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::foundation::{ExactActorRef, GameSessionId};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::list_training::{Listed, Take};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn list_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Option<TrainingSave> {
        self.owners
            .list_training(actor, session, force, budget)
            .await
    }
}
