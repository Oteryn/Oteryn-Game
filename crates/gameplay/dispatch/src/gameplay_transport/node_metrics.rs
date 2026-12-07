//! Timing for completed source-owner ticks on the node's primary Channel.

use oteryn_error_codes::metrics::{Histogram, Registry};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

static LAST_TICK_NS: AtomicU64 = AtomicU64::new(0);

/// Elapsed time of the latest completed primary-Channel source-owner tick.
#[must_use]
pub fn last_channel_tick_time() -> Option<Duration> {
    LAST_TICK_NS
        .load(Ordering::Relaxed)
        .checked_sub(1)
        .map(Duration::from_nanos)
}

pub(super) fn record_channel_tick(elapsed: Duration) {
    static TICKS: OnceLock<Arc<Histogram>> = OnceLock::new();
    let histogram =
        TICKS.get_or_init(|| Registry::global().histogram("channel_source_tick_ms", &[]));
    histogram.observe(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
    let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    LAST_TICK_NS.store(nanos.saturating_add(1), Ordering::Relaxed);
}
