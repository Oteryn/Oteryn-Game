//! Native workers publish only milestone flags to the Bevy scenario runner.
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Default)]
pub struct Trace {
    flags: Arc<AtomicU8>,
    /// The `GameplayEntryError::class` of the first failed admission.
    admission_failure: Arc<OnceLock<&'static str>>,
}

#[derive(Clone, Copy)]
pub enum Milestone {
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

    pub const fn observed(self, flags: u8) -> bool {
        flags & self.bit() != 0
    }
}

impl Trace {
    pub fn mark(&self, event: Milestone) {
        self.flags.fetch_or(event.bit(), Ordering::Release);
    }

    pub fn flags(&self) -> u8 {
        self.flags.load(Ordering::Acquire)
    }

    /// Marks `AdmissionFailed`, keeping the class of the first failure for the event log.
    pub fn fail_admission(&self, class: &'static str) {
        let _ = self.admission_failure.set(class);
        self.mark(Milestone::AdmissionFailed);
    }

    pub fn admission_failure(&self) -> Option<&'static str> {
        self.admission_failure.get().copied()
    }
}
