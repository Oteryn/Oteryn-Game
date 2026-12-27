//! Actual actor-end/checkpoint D151 save. Unknown outcomes retain the original
//! occurrence in the player's existing state and reconcile before new attempts.
use super::super::ComposedFreshAdmission;
use crate::durability::DurabilityError;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::AdmissionRetryBudget;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::training_save::TRAINING_READBACK_BARRIER;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn lock_training_turn(
        &self,
        character: crate::domain::CharacterId,
    ) -> Result<
        (
            RevisionSlot,
            tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
            tokio::sync::MutexGuard<'_, super::ChannelSpellStates>,
        ),
        DurabilityError,
    > {
        let deadline = crate::gameplay_transport::operation_deadline(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        crate::gameplay_transport::within_operation(deadline, async {
            loop {
                let slot = self
                    .root
                    .without_holder_reservation(self.revision_sequencer.acquire(character))
                    .await;
                let Ok(runtime) = self.runtime.try_lock() else {
                    drop(slot);
                    drop(
                        self.root
                            .without_holder_reservation(self.runtime.lock())
                            .await,
                    );
                    continue;
                };
                let Ok(states) = self.states.spell_states.try_lock() else {
                    drop((runtime, slot));
                    drop(
                        self.root
                            .without_holder_reservation(self.states.spell_states.lock())
                            .await,
                    );
                    continue;
                };
                return (slot, runtime, states);
            }
        })
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)
    }

    pub(in crate::gameplay_transport) async fn save_spell_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> TrainingSave {
        self.combat()
            .save_spell_training(actor, session, force)
            .await
    }

    pub(in crate::gameplay_transport) async fn save_spell_training_checked(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<TrainingSave, DurabilityError> {
        self.combat()
            .save_spell_training_checked(actor, session, force)
            .await
    }

    pub(in crate::gameplay_transport) async fn run_training_checkpoints(
        &self,
        shutdown: &oteryn_foundation::CancellationToken,
    ) {
        self.combat().run_training_checkpoints(shutdown).await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn run_training_checkpoint_attempt(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> TrainingSave {
        self.combat()
            .run_training_checkpoint_attempt(actor, session)
            .await
    }

    pub(in crate::gameplay_transport) async fn await_pending_commit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        kind: &str,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), crate::gameplay_transport::HolderBusy> {
        self.combat()
            .await_pending_commit(actor, session, kind, budget)
            .await
    }

    pub(in crate::gameplay_transport) async fn save_periodic_spell_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> TrainingSave {
        self.combat()
            .save_periodic_spell_training(actor, session)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn save_spell_training_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        self.combat()
            .save_spell_training_with_budget(actor, session, force, budget)
            .await
    }

    pub(in crate::gameplay_transport) async fn save_spell_training_checked_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<TrainingSave, DurabilityError> {
        self.combat()
            .save_spell_training_checked_with_budget(actor, session, force, budget)
            .await
    }
}
