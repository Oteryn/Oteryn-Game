//! The end of a session's play in the list of its Channel, and what the list forbids meanwhile.
//!
//! Whoever ends a session durably, or moves it to another scope, calls
//! [`ComposedFreshAdmission::leave_list`] first and keeps the answer until the outcome is known.
//! Then the play that the player was shown is saved before the lease ends, and no new session of
//! the Character can begin with rows that are behind. `every_end_of_a_session_saves_its_list_first`
//! names all these places.
//!
//! The caller holds no lane, no `RevisionSlot` and no guard of the runtime: the save needs them.
use super::channel_journal::{ChannelJournal, CommitFirst, Ended, Play};
use super::connection::AdmittedSession;
use super::{ComposedFreshAdmission, GraceExpiryResult, TerminalRelease};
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

/// A Channel without a list never holds.
pub(super) fn holds(journal: Option<&ChannelJournal>) -> bool {
    journal.is_some_and(|journal| matches!(journal.play(), Play::Held | Play::HeldTooLong))
}

/// A Channel without a list takes every session.
pub(super) fn lets_in(journal: Option<&ChannelJournal>) -> bool {
    journal.is_none_or(ChannelJournal::accepts_sessions)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// `None`: not everything is saved within `wait`, or another action has one of the sessions.
    /// Nothing may be ended then, and all of them play on. A session without a list, such as one
    /// in a House or an Instance, has nothing to save. The used charges of its weapons that no list
    /// takes are written here: a Channel may make no list, and one in a brake or a hold takes no
    /// item. A weapon that they emptied is ended by the last clock of the session.
    pub(super) async fn leave_list(
        &self,
        fences: impl IntoIterator<Item = CurrentCharacterItemFence>,
        wait: Duration,
    ) -> Option<Leaving<'_>> {
        let deadline = Instant::now() + wait;
        let mut left = Vec::new();
        for fence in fences {
            let learned = self.learn_before_the_end(&fence);
            tokio::time::timeout_at(deadline, learned).await.ok()?;
            let Some((journal, session)) = self.journal_of(&fence) else {
                let written = self.write_unlisted_charges(&fence, true);
                if !tokio::time::timeout_at(deadline, written).await.ok()? {
                    return None;
                }
                continue;
            };
            self.states
                .timed_items
                .weapon_charges
                .record(&fence, journal);
            let ready = journal.leave(session, deadline).await.ok()?;
            let written = self.write_owed_charges(&fence, true);
            if !tokio::time::timeout_at(deadline, written).await.ok()? {
                return None;
            }
            left.push((ready, session));
        }
        Some(Leaving(left))
    }

    /// Unsaved play is too old, or the Channel settles its debts before it stops, so nobody moves,
    /// hurts or is hurt. Every loop that does any of it asks this first, and every input of a
    /// player.
    pub(super) fn stands_still(&self) -> bool {
        self.states.input_gate.stands_still()
            || holds(self.states.journal.get().map(|journal| &**journal))
    }

    /// Whether a new session may enter this Channel. A resumed one always may.
    pub(super) fn accepts_sessions(&self) -> bool {
        lets_in(self.states.journal.get().map(|journal| &**journal))
    }

    /// Whether the list wants this connection closed. A session whose unsaved play went back is
    /// ended as after a kick, because its memory shows what is not stored: the player enters again
    /// and loads what is. In a long hold and without the right to the Channel nothing can be
    /// ended, so the session keeps its grace.
    pub(super) async fn closed_by_the_list(&self, admitted: AdmittedSession) -> bool {
        let ended = admitted.item_fence.and_then(|fence| {
            let (journal, session) = self.journal_of(&fence)?;
            journal.ending(session)
        });
        let Some(ended) = ended else { return false };
        super::operator_event(&format!("event=channel_session_closed reason={ended:?}"));
        if ended == Ended::Over
            && let Some(controller) = admitted.controller
            && Box::pin(
                self.release_terminal(admitted, TerminalRelease::StaffKick(controller.transport)),
            )
            .await
                != GraceExpiryResult::Released
        {
            // The connection is closed in any case, and the end of its grace does the rest.
            super::operator_event("event=channel_session_release_deferred");
        }
        true
    }
}
