//! The end of a session's play in the list of its Channel.
//!
//! Whoever ends a session durably, or moves it to another scope, calls
//! [`ComposedFreshAdmission::leave_list`] first and keeps the answer until the outcome is known.
//! Then the play that the player was shown is saved before the lease ends, and no new session of
//! the Character can begin with rows that are behind. `every_end_of_a_session_saves_its_list_first`
//! names all these places.
//!
//! The caller holds no lane, no `RevisionSlot` and no guard of the runtime: the save needs them.
use super::ComposedFreshAdmission;
use super::channel_journal::CommitFirst;
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use std::time::Duration;
use tokio::time::Instant;

/// How long the end of a session waits for the save. A logout has five seconds for all of its
/// steps, and one that is refused here is tried again.
pub(super) const LEFT_WITHIN: Duration = Duration::from_secs(2);

/// These sessions add nothing to their list, and all they added is saved. Dropped without
/// [`Leaving::released`], their play goes on.
#[must_use]
pub(super) struct Leaving<'a>(Vec<(CommitFirst<'a>, SaveSession)>);

impl Leaving<'_> {
    /// The end is durable. A late change of these sessions is refused from now on.
    pub(super) fn released(self) {
        for (ready, session) in self.0 {
            ready.released(session);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// `None`: not everything is saved within `wait`, or another action has one of the sessions.
    /// Nothing may be ended then, and all of them play on. A session without a list, such as one
    /// in a House or an Instance, needs nothing.
    pub(super) async fn leave_list(
        &self,
        fences: impl IntoIterator<Item = CurrentCharacterItemFence>,
        wait: Duration,
    ) -> Option<Leaving<'_>> {
        let deadline = Instant::now() + wait;
        let mut left = Vec::new();
        for fence in fences {
            let Some((journal, session)) = self.journal_of(&fence) else {
                continue;
            };
            left.push((journal.leave(session, deadline).await.ok()?, session));
        }
        Some(Leaving(left))
    }
}
