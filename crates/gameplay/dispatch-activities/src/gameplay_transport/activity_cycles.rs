//! Poll each live Instance's existing autonomous owners alongside the shared
//! handoff/deadline pass. SQL in one pass never stops another room's native AI.

use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::ScopeKey;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type ActivityCycleFuture<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

pub type ActivityCycleJob<'a> = (ScopeKey, Arc<CancellationToken>, ActivityCycleFuture<'a>);

pub type ActivityRecoveryJob<'a> = (Vec<u8>, ActivityCycleFuture<'a>);

/// Interval between the lifecycle's ownerless database traversals (NBHOG-1).
pub const ACTIVITY_DURABLE_SCAN_CADENCE: std::time::Duration = std::time::Duration::from_secs(1);

/// The heartbeat polls rooms every 50 ms; the departed-recovery and due-room traversals lock every
/// admission relation, so they run at most once per [`ACTIVITY_DURABLE_SCAN_CADENCE`], the first
/// heartbeat included.
pub struct ActivityDurableScan {
    pub next: tokio::time::Instant,
}

impl ActivityDurableScan {
    pub const fn new(now: tokio::time::Instant) -> Self {
        Self { next: now }
    }

    pub fn due(&mut self, now: tokio::time::Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + ACTIVITY_DURABLE_SCAN_CADENCE;
        true
    }
}
