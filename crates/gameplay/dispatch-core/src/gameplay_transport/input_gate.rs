//! Core part of `gameplay_transport::input_gate`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_foundation::CancellationToken;
use tokio::sync::RwLock;
use tokio::sync::RwLockReadGuard;

/// Held while one admission or one command runs; releases the gate's drain on drop.
pub struct InputPermit<'a>(#[allow(dead_code)] Option<RwLockReadGuard<'a, ()>>);

impl InputPermit<'_> {
    /// A permit of an authority with no gate (transport-only fixtures).
    pub const fn ungated() -> Self {
        Self(None)
    }
}

#[derive(Debug, Default)]
pub struct InputGate {
    closed: CancellationToken,
    still: CancellationToken,
    running: RwLock<()>,
}

impl InputGate {
    /// A permit to run one admission or command, or `None` once the gate is closed. The closed
    /// flag is read under the permit, so a permit granted before [`Self::quiesce`] returns is
    /// always drained by it.
    pub async fn enter(&self) -> Option<InputPermit<'_>> {
        // A closed gate refuses at once instead of queuing behind the drain.
        if self.closed.is_cancelled() {
            return None;
        }
        let guard = self.running.read().await;
        if self.closed.is_cancelled() {
            return None;
        }
        Some(InputPermit(Some(guard)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn hold_test_writer(&self) -> impl Drop + '_ {
        self.running.write().await
    }

    pub async fn closed(&self) {
        self.closed.cancelled().await;
    }

    /// The Channel settles what is owed before it stops: from now on nobody hits or is hurt.
    pub(super) fn stand_still(&self) {
        self.still.cancel();
    }

    pub(super) fn stands_still(&self) -> bool {
        self.still.is_cancelled()
    }

    /// Close the gate, then wait until every permit granted before is released. New work is
    /// refused from the first instruction on; the node bounds this wait with its flush budget.
    pub async fn quiesce(&self) {
        self.closed.cancel();
        drop(self.running.write().await);
    }
}
