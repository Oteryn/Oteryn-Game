//! One deadline per conversation. Every customer and focus lookup observes expiry,
//! including NPC movement and capacity, without a background task per greeting.
use super::{ChatRuntime, ChatSession, ExactActorRef, GameSessionId};
use tokio::time::{Duration, Instant};

impl ChatSession {
    pub(super) fn focus(&self) -> Option<ExactActorRef> {
        if self.dismissal.is_some_and(|(generation, deadline)| {
            generation == self.joined && Instant::now() >= deadline
        }) {
            return None;
        }
        self.engaged
    }
}

impl ChatRuntime {
    /// Do not close a newer greeting, even one with the same NPC.
    pub fn dismiss_generation(&self, session: GameSessionId, joined: u64) -> bool {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
            && entry.joined == joined
            && entry.focus().is_some()
        {
            entry.engaged = None;
            return true;
        }
        false
    }

    pub fn dismiss_after(&self, session: GameSessionId, joined: u64, delay: Duration) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
            && entry.joined == joined
            && entry.focus().is_some()
            && entry
                .dismissal
                .is_none_or(|(generation, _)| generation != joined)
        {
            entry.dismissal = Some((joined, Instant::now() + delay));
        }
    }
}
