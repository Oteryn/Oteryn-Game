//! Soulpit uses the existing world owner, independently of connected player loops.

use crate::gameplay_transport::soulpit::handoff_owner::{READ_RETRY_MICROS, SoulpitWake};
use std::time::Duration;
use tokio::time::Instant;

pub const OWNER_PASS_RETRY_WINDOW: Duration = Duration::from_millis(500);

pub const OWNER_PASS_BACKOFF: Duration = Duration::from_micros(READ_RETRY_MICROS);

pub async fn wait_for_discovery_retry<F: Future<Output = ()>>(
    deadline: Instant,
    ready: impl Fn() -> bool,
    holder_returned: impl Fn() -> F,
) {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let latest = (now + Duration::from_micros(READ_RETRY_MICROS)).min(deadline);
        // Subscribe before sampling readiness so a return on either side of
        // the subscription is visible to this retry.
        let returned = holder_returned();
        if ready() {
            return;
        }
        let _ = tokio::time::timeout_at(latest, returned).await;
    }
}

pub async fn wait_for_wake<F: Future<Output = ()>>(
    wake: SoulpitWake,
    global_due: u64,
    now_micros: u64,
    ready: impl Fn() -> bool,
    holder_returned: impl Fn() -> F,
) {
    let due = wake
        .scheduled_due()
        .map_or(global_due, |due| due.min(global_due));
    let deadline = Instant::now() + Duration::from_micros(due.saturating_sub(now_micros));
    if matches!(wake, SoulpitWake::DiscoveryBusy { .. }) {
        // Readiness is a hint. The next pass still has to obtain its own grant.
        wait_for_discovery_retry(deadline, ready, holder_returned).await;
    } else {
        tokio::time::sleep_until(deadline).await;
    }
}
