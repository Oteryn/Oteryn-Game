//! Core part of `gameplay_transport::item_use::gourmet::pending`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::spell::cast::PlayerSpellState;

#[derive(Debug, Clone)]
pub struct PendingUse {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: CurrentCharacterItemFence,
    pub request: GourmetUseRequest,
    pub prepared: PlayerSpellState,
    pub before_revision: u64,
}

impl PendingUse {
    pub fn new(
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        request: GourmetUseRequest,
        prepared: PlayerSpellState,
        before_revision: u64,
    ) -> Self {
        Self {
            actor,
            session,
            fence,
            request,
            prepared,
            before_revision,
        }
    }

    /// Park before awaiting the native writer. Cancellation therefore leaves the
    /// same item occurrence and successor available to the next owner pass.
    pub fn park(self, states: &mut ChannelSpellStates) -> bool {
        if states
            .pending_gourmet
            .iter()
            .any(|p| p.actor == self.actor && p.session == self.session)
            || !states.actors.iter().any(|(actor, session, state)| {
                *actor == self.actor
                    && *session == self.session
                    && state.revision() == self.before_revision
            })
            || self.fence.game_session_id != self.session
            || self.prepared.revision() != self.before_revision.saturating_add(1)
        {
            return false;
        }
        if states.pending_gourmet.try_reserve(1).is_err() {
            return false;
        }
        states.pending_gourmet.push(self);
        true
    }
}
