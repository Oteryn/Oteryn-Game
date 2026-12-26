//! What the write connections of this process do, in numbers: no name, no Character and no item.
//!
//! The counts only go up, so each reader keeps its last ones and asks for the difference. They
//! belong to the process. Outside of tests it has one root.
use super::{DurabilityRoot, holder_wait_forbidden};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A transaction that needed so long for the relation lock and the locks of its owners has
/// waited for another one. Without a wait these are one or two short statements.
const LOCK_WAIT: Duration = Duration::from_millis(5);

static COUNTS: Mutex<WriteCounts> = Mutex::new(WriteCounts {
    commits: 0,
    wait: Spread::new(),
    lock_waits: 0,
    deadlocks: 0,
    serialization_failures: 0,
});
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Durations as counts, each rounded down by 3 percent at most, so a minute with a million of
/// them takes no more memory than one with a thousand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spread {
    counts: BTreeMap<u64, u64>,
    total: u64,
}

impl Spread {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counts: BTreeMap::new(),
            total: 0,
        }
    }

    pub fn add(&mut self, value: Duration) {
        let micros = u64::try_from(value.as_micros()).unwrap_or(u64::MAX);
        // The six highest bits stay.
        let cut = (u64::BITS - micros.leading_zeros()).saturating_sub(6);
        *self.counts.entry((micros >> cut) << cut).or_default() += 1;
        self.total += 1;
    }

    /// The value that `percent` of all durations do not exceed. Zero when there is none.
    #[must_use]
    pub fn percentile(&self, percent: u64) -> Duration {
        let rank = self.total.saturating_mul(percent).div_ceil(100).max(1);
        let mut seen = 0;
        for (micros, count) in &self.counts {
            seen += count;
            if seen >= rank {
                return Duration::from_micros(*micros);
            }
        }
        Duration::ZERO
    }

    /// The durations that came after `earlier`, a former state of this one.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        let counts = self.counts.iter().filter_map(|(micros, count)| {
            let new = count.saturating_sub(earlier.counts.get(micros).copied().unwrap_or(0));
            (new > 0).then_some((*micros, new))
        });
        Self {
            counts: counts.collect(),
            total: self.total.saturating_sub(earlier.total),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WriteCounts {
    /// Transactions whose COMMIT was acknowledged.
    pub commits: u64,
    /// How long the requests that may wait for a write connection had to wait. One that gave up is
    /// among them, one that was refused at once is not.
    pub wait: Spread,
    /// Transactions that needed 5 ms or longer for the locks they begin with.
    pub lock_waits: u64,
    /// Transactions that PostgreSQL ended to break a deadlock (40P01).
    pub deadlocks: u64,
    /// Statements and COMMITs refused with 40001. The owner of nearly every one repeats it.
    pub serialization_failures: u64,
}

impl WriteCounts {
    /// What was counted after `earlier`, a former state of these counts.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            commits: self.commits.saturating_sub(earlier.commits),
            wait: self.wait.since(&earlier.wait),
            lock_waits: self.lock_waits.saturating_sub(earlier.lock_waits),
            deadlocks: self.deadlocks.saturating_sub(earlier.deadlocks),
            serialization_failures: self
                .serialization_failures
                .saturating_sub(earlier.serialization_failures),
        }
    }
}

/// The write connections now, and all counts since the process started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteFigures {
    /// Open connections with a pass. While passes run beside each other, the holder that they keep
    /// from the others is one of these too.
    pub in_use: u64,
    /// Open connections without a pass. They close after ten minutes without one.
    pub idle: u64,
    /// Requests that wait for a connection.
    pub waiting: u64,
    pub counts: WriteCounts,
}

impl DurabilityRoot {
    /// Read the figures. This takes no connection.
    #[must_use]
    pub fn write_figures(&self) -> WriteFigures {
        let (mut open, mut idle) = (0_u64, 0_u64);
        for pool in std::iter::once(&self.pool).chain(self.write_lanes.pools()) {
            open += u64::from(pool.size());
            idle += u64::try_from(pool.num_idle()).unwrap_or(0);
        }
        let counts = COUNTS.lock().map(|counts| counts.clone());
        WriteFigures {
            in_use: open.saturating_sub(idle),
            idle,
            waiting: WAITING.load(Ordering::Relaxed),
            counts: counts.unwrap_or_default(),
        }
    }
}

fn count(change: impl FnOnce(&mut WriteCounts)) {
    if let Ok(mut counts) = COUNTS.lock() {
        change(&mut counts);
    }
}

pub(super) fn committed() {
    count(|counts| counts.commits += 1);
}

/// The locks at the start of a transaction, asked for at `started`, were given or refused.
pub(super) fn locks_answered(started: Instant) {
    if started.elapsed() >= LOCK_WAIT {
        count(|counts| counts.lock_waits += 1);
    }
}

/// PostgreSQL refused a statement or a COMMIT, and its owner gets the error now.
pub(in crate::durability) fn refused(error: &sqlx::Error) {
    let Some(code) = error.as_database_error().and_then(|error| error.code()) else {
        return;
    };
    match code.as_ref() {
        "40P01" => count(|counts| counts.deadlocks += 1),
        "40001" => count(|counts| counts.serialization_failures += 1),
        _ => {}
    }
}

/// One request for a write connection, until it has its answer or is given up.
pub(super) struct Waiting {
    since: Instant,
    may_wait: bool,
    served: bool,
}

impl Waiting {
    pub(super) fn begin() -> Self {
        WAITING.fetch_add(1, Ordering::Relaxed);
        Self {
            since: Instant::now(),
            may_wait: !holder_wait_forbidden(),
            served: false,
        }
    }

    pub(super) fn served(mut self) {
        self.served = true;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        WAITING.fetch_sub(1, Ordering::Relaxed);
        if self.served || self.may_wait {
            let waited = self.since.elapsed();
            count(|counts| counts.wait.add(waited));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_gets_what_came_after_its_last_look() {
        let millis = Duration::from_millis;
        let mut before = WriteCounts {
            commits: 5,
            ..WriteCounts::default()
        };
        before.wait.add(millis(400));
        let mut now = before.clone();
        assert_eq!(now.since(&before), WriteCounts::default());
        assert_eq!(now.since(&before).wait.percentile(99), Duration::ZERO);
        now.commits = 7;
        now.deadlocks = 1;
        now.wait.add(millis(400));
        now.wait.add(Duration::from_micros(30));
        let new = now.since(&before);
        assert_eq!((new.commits, new.deadlocks, new.lock_waits), (2, 1, 0));
        assert_eq!(new.wait.percentile(50), Duration::from_micros(30));
        let slow = new.wait.percentile(99);
        assert!(slow <= millis(400) && slow >= millis(387), "{slow:?}");
        assert_eq!(now.since(&WriteCounts::default()), now);
    }
}
