//! Core part of `gameplay_transport::list_end`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use super::channel_journal::{ChannelJournal, CommitFirst, Play};
use crate::durability::channel_batch::SaveSession;

/// These sessions add nothing to their list, and all they added is saved. Dropped without
/// [`Leaving::released`], their play goes on.
#[must_use]
pub struct Leaving<'a>(pub Vec<(CommitFirst<'a>, SaveSession)>);

impl Leaving<'_> {
    /// The end is durable. A late change of these sessions is refused from now on.
    pub fn released(self) {
        for (ready, session) in self.0 {
            ready.released(session);
        }
    }
}

/// A Channel without a list never holds.
pub fn holds(journal: Option<&ChannelJournal>) -> bool {
    journal.is_some_and(|journal| matches!(journal.play(), Play::Held | Play::HeldTooLong))
}

/// A Channel without a list takes every session.
pub fn lets_in(journal: Option<&ChannelJournal>) -> bool {
    journal.is_none_or(ChannelJournal::accepts_sessions)
}

impl AdmissionOwners<'_, '_, '_> {
    /// Unsaved play is too old, or the Channel settles its debts before it stops, so nobody moves,
    /// hurts or is hurt. Every loop that does any of it asks this first, and every input of a
    /// player.
    pub fn stands_still(&self) -> bool {
        self.states.input_gate.stands_still()
            || holds(self.states.journal.get().map(|journal| &**journal))
            || !self.hold_ended()
    }

    /// The end of a hold: every running clock of the players goes on where it stood, once. While
    /// somebody works on them the Channel stands still a moment longer.
    fn hold_ended(&self) -> bool {
        let Some(journal) = self.states.journal.get().filter(|one| one.hold_to_end()) else {
            return true;
        };
        let Ok(_runtime) = self.runtime.try_lock() else {
            return false;
        };
        let (Ok(mut spells), Ok(mut equipment)) = (
            self.states.spell_states.try_lock(),
            self.states.timed_items.sessions.try_lock(),
        ) else {
            return false;
        };
        let by = u64::try_from(journal.end_hold().as_micros()).unwrap_or(u64::MAX);
        let now = self.owner_now().get();
        spells.shift_held_time(by, now);
        for item in equipment
            .values_mut()
            .flat_map(|session| session.items.values_mut())
        {
            item.shift_held_time(by / 1_000, now / 1_000);
        }
        for clock in self.states.timed_items.imbuement_clocks().values_mut() {
            clock.shift_held_time(by, now);
        }
        true
    }

    /// Whether a new session may enter this Channel. A resumed one always may.
    pub fn accepts_sessions(&self) -> bool {
        lets_in(self.states.journal.get().map(|journal| &**journal))
    }
}
