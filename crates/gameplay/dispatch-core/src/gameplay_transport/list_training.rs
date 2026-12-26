//! Core part of `gameplay_transport::list_training`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_spell::ChannelSpellStates;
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
