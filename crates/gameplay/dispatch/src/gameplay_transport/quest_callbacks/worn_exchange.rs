//! The worn items that a quest script changes: one becomes another in its slot, or falls to the
//! ground. Both are durable writes of the server. They never wait for the unsaved play of the
//! player: a write that meets some asks for its save and comes again with the next turn.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn exchange_worn(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        arg3: (&'static str, &'static str),
    ) -> bool {
        self.quests().exchange_worn(arg1, command, arg3).await
    }

    pub(super) async fn drop_worn(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        items: &'static [String],
    ) -> bool {
        self.quests().drop_worn(arg1, command, items).await
    }
}
