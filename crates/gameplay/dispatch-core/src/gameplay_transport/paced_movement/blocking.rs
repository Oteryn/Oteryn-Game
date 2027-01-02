//! Core part of `gameplay_transport::paced_movement::blocking`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

/// The shortest time between two `step_blocked` lines of one cause in one Channel.
pub const LOG_INTERVAL: Duration = Duration::from_secs(1);

/// A client that keeps walking into a wall blocks a step per input. Each cause logs at most
/// once per `LOG_INTERVAL`; its next line counts the ones left out. A leaf lock, never held
/// across an await.
#[derive(Default)]
pub struct BlockedStepLog(std::sync::Mutex<BTreeMap<&'static str, (Instant, u64)>>);

impl BlockedStepLog {
    /// The blocks of `cause` left out since its last line, or `None` when this one is left out.
    pub fn admit(&self, cause: &'static str, now: Instant) -> Option<u64> {
        let mut causes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match causes.entry(cause) {
            Entry::Vacant(entry) => {
                entry.insert((now, 0));
                Some(0)
            }
            Entry::Occupied(mut entry) => {
                let (logged, suppressed) = entry.get_mut();
                if now.saturating_duration_since(*logged) < LOG_INTERVAL {
                    *suppressed = suppressed.saturating_add(1);
                    return None;
                }
                *logged = now;
                Some(std::mem::take(suppressed))
            }
        }
    }
}
