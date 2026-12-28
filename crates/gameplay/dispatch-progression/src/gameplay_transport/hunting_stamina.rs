//! Session-local stamina, saved by the existing actor checkpoint/logout/death path.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub async fn flush_stamina_for_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> bool {
        if self.owes_training(session) {
            return false;
        }
        if !self
            .states
            .spell_states
            .lock()
            .await
            .stamina_to_flush(actor, session)
        {
            return true;
        }
        let budget = AdmissionRetryBudget::for_command(self.root);
        if !self
            .flush_prey_under_lane_with_budget(session, permit, &budget)
            .await
        {
            return false;
        }
        for resting in [true, false] {
            for _ in 0..2 {
                let result = if resting {
                    self.save_resting_stamina_after_prey(actor, session, &budget)
                        .await
                } else {
                    self.save_hunting_stamina_after_prey(actor, session, &budget)
                        .await
                };
                match result {
                    TrainingSave::Saved => {}
                    TrainingSave::NotApplicable => break,
                    TrainingSave::FencedOut | TrainingSave::Unknown => return false,
                }
            }
        }
        true
    }
}
