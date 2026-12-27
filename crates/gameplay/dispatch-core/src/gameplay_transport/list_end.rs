//! Core part of `gameplay_transport::list_end`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use super::channel_journal::ChannelJournal;
use super::channel_journal::Play;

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
    }

    /// Whether a new session may enter this Channel. A resumed one always may.
    pub fn accepts_sessions(&self) -> bool {
        lets_in(self.states.journal.get().map(|journal| &**journal))
    }
}
