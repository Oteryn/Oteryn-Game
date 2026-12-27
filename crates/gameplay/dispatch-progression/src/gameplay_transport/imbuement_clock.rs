//! Server-owned eligible-time sampling. The spell lane serializes equipment moves,
//! checkpoints and release; no client command or capability advances these clocks.

#[cfg(any(test, feature = "test-support"))]
use crate::durability::imbuement::ImbuementCheckpoint;
#[cfg(any(test, feature = "test-support"))]
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementClock;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FAIL_NEXT_WORN_IMBUEMENT_READ: std::cell::Cell<bool>;
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub fn seed_pending_imbuement_for_test(
        &self,
        session: GameSessionId,
        pending: ImbuementCheckpoint,
    ) {
        let timed = &self.states.timed_items;
        let mut clocks = timed.imbuement_clocks();
        let mut clock = ImbuementClock::new(0, timed.next_imbuement_revision());
        clock.pending = Some(pending);
        clock.fail_write(0);
        clocks.insert(session, clock);
    }
}
//! Server-owned eligible-time sampling. The spell lane serializes equipment moves,
//! checkpoints and release; no client command or capability advances these clocks.

#[cfg(any(test, feature = "test-support"))]
use crate::durability::imbuement::ImbuementCheckpoint;
#[cfg(any(test, feature = "test-support"))]
use crate::foundation::GameSessionId;
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementClock;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FAIL_NEXT_WORN_IMBUEMENT_READ: std::cell::Cell<bool>;
}

#[cfg(any(test, feature = "test-support"))]
impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub fn seed_pending_imbuement_for_test(
        &self,
        session: GameSessionId,
        pending: ImbuementCheckpoint,
    ) {
        let timed = &self.states.timed_items;
        let mut clocks = timed.imbuement_clocks();
        let mut clock = ImbuementClock::new(0, timed.next_imbuement_revision());
        clock.pending = Some(pending);
        clock.fail_write(0);
        clocks.insert(session, clock);
    }
}
