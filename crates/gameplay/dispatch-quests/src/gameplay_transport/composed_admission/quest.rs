//! Part of `gameplay_transport::composed_admission::quest`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::QUEST_OBLIGATION_RETRY;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Refresh `session` on the owner cadence after the backoff.
    pub fn schedule_quest_refresh(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.retry_at = Some(std::time::Instant::now() + QUEST_OBLIGATION_RETRY);
        }
    }

    /// As [`Self::schedule_quest_refresh`] after a read that a busy database did not answer: soon.
    pub fn schedule_unread_refresh(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            let soon = std::time::Instant::now()
                + oteryn_gameplay_dispatch_core::gameplay_transport::QUEST_UNREAD_RETRY;
            entry.retry_at = Some(entry.retry_at.map_or(soon, |at| at.min(soon)));
        }
    }
}

/// `Some(recover)` when the owner cadence refreshes a session now: a terrain controller is
/// queued or the retry backoff has passed. Taking the session clears its retry, so the refresh
/// reads the Makeshift consume receipts (`recover`) whenever a retry was pending, due or not: a
/// Makeshift use arms one before its consume ([`ComposedFreshAdmission::schedule_quest_refresh`]).
pub fn cadence_refresh(
    terrain: bool,
    retry_at: Option<std::time::Instant>,
    now: std::time::Instant,
) -> Option<bool> {
    (terrain || retry_at.is_some_and(|at| at <= now)).then_some(retry_at.is_some())
}
