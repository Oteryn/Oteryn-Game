//! What a quest script knows about its player's items, the feigned death, items that a player
//! uses on nothing, and the scripts after a credit.
use super::*;
use std::sync::Arc;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn worn_now(&self, session: GameSessionId) -> Option<Arc<[String]>> {
        self.quests().worn_now(session)
    }

    #[cfg(test)]
    pub(super) fn disguise(
        &self,
        arg1: (&ChannelRuntimeV1, &mut ChannelSpellStates),
        arg2: (ExactActorRef, GameSessionId),
        look: Option<(u16, u32)>,
    ) {
        self.quests().disguise(arg1, arg2, look);
    }
}
