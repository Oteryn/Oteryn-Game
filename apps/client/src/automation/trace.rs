//! Native workers publish only milestone flags to the Bevy scenario runner.
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Default)]
pub(crate) struct Trace(Arc<AtomicU8>);

#[derive(Clone, Copy)]
pub(crate) enum Milestone {
    LoginStarted,
    OauthRedirectReceived,
    CharacterSelected,
    Admitted,
    SnapshotCommitted,
    LoggedOut,
    AdmissionFailed,
    SessionEnded,
}

impl Milestone {
    const fn bit(self) -> u8 {
        1 << self as u8
    }

    pub(crate) const fn observed(self, flags: u8) -> bool {
        flags & self.bit() != 0
    }
}

impl Trace {
    pub(crate) fn mark(&self, event: Milestone) {
        self.0.fetch_or(event.bit(), Ordering::Release);
    }

    pub(crate) fn flags(&self) -> u8 {
        self.0.load(Ordering::Acquire)
    }
}
