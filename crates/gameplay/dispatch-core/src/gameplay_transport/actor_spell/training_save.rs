//! Core part of `gameplay_transport::actor_spell::training_save`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::DurabilityError;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::AdmissionOwners;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingSave {
    NotApplicable,
    Saved,
    FencedOut,
    Unknown,
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn lock_training_turn(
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
}
