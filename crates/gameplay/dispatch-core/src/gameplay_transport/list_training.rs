//! Core part of `gameplay_transport::list_training`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use super::actor_spell::ChannelSpellStates;
use super::channel_journal::ChannelJournal;
use crate::durability::channel_batch::SaveSession;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;

impl ChannelSpellStates {
    pub fn waits_to_train(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.actors.iter().any(|(owned, played, state)| {
            *owned == actor && *played == session && state.has_training_to_flush()
        })
    }

    /// The last banked stamina and what hunting left of it. `None` while a direct write of the
    /// stamina is not settled. Stamina that grew is not in the answer.
    pub fn listed_stamina(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u16, u16)> {
        if self.item_uses.stamina_extension_pending(actor, session) {
            return None;
        }
        self.hunting_stamina
            .iter()
            .find_map(|state| state.spent(actor, session))
    }

    pub fn stamina_is_listed(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        minutes: u16,
    ) {
        for state in &mut self.hunting_stamina {
            if state.activity_matches(actor, session) {
                state.bank(minutes);
            }
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// Whether an entry with training of `session` is unsaved. A writer outside the list asks this
    /// under the lock of the spell states, and writes nothing then.
    pub fn owes_training(&self, session: GameSessionId) -> bool {
        self.states
            .journal
            .get()
            .is_some_and(|journal| journal.owes_training(session))
    }

    /// Whether the next round of the saver takes the hunting stamina of `session` along with the
    /// tries and the mana that wait.
    pub async fn next_round_trains(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.training_list(session).is_some()
            && self
                .states
                .spell_states
                .lock()
                .await
                .waits_to_train(actor, session)
    }

    pub fn training_list(&self, session: GameSessionId) -> Option<(&ChannelJournal, SaveSession)> {
        let journal: &ChannelJournal = self.states.journal.get()?;
        let owner = self
            .states
            .last_positions
            .listed(session)
            .or_else(|| journal.session_of(session))?;
        Some((journal, owner))
    }
}
