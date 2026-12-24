//! Which writes of this process can end the short cut of an ordinary player.
use std::sync::atomic::{AtomicU64, Ordering};

static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Held by a transaction that can store a ban, a disconnect order, a staff right or a session
/// revocation, until its COMMIT has answered. Its end, on every way out, makes every Channel of
/// this process forget which sessions are ordinary: the next visibility round of each player
/// reads the session itself.
#[must_use = "the change is announced when this is dropped"]
pub struct EnforcementChange(());

impl EnforcementChange {
    #[must_use]
    pub fn begin() -> Self {
        Self(())
    }
}

impl Drop for EnforcementChange {
    fn drop(&mut self) {
        CHANGES.fetch_add(1, Ordering::AcqRel);
    }
}

/// The number of announced changes. A read that began under an older number is not used.
pub fn enforcement_changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}
