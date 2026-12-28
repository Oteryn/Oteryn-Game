//! Core part of `gameplay_transport::channel_journal::figures`, moved unchanged from `oteryn-gameplay-dispatch`.

pub use crate::durability::Spread;
use std::time::Duration;
use tokio::time::Instant;

/// What the list did since `since`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Figures {
    pub since: Instant,
    /// Entries that play put into the list. A value that takes the place of an older one that
    /// still waits is not one more.
    pub produced: u64,
    pub saved: u64,
    /// Committed transactions. Each saves a group of entries.
    pub groups: u64,
    /// From an action until its COMMIT was answered.
    pub lag: Spread,
    /// From the first statement of a save until its COMMIT was answered, without the wait for a
    /// connection.
    pub transaction: Spread,
    /// The age of the oldest entry that is not saved now.
    pub oldest: Duration,
}

impl Figures {
    pub const fn new(since: Instant) -> Self {
        Self {
            since,
            produced: 0,
            saved: 0,
            groups: 0,
            lag: Spread::new(),
            transaction: Spread::new(),
            oldest: Duration::ZERO,
        }
    }

    /// A save was committed at `now`, with entries from these moments.
    pub fn group(
        &mut self,
        now: Instant,
        born: impl Iterator<Item = Instant>,
        transaction: Duration,
    ) {
        for moment in born {
            self.saved += 1;
            self.lag.add(now.saturating_duration_since(moment));
        }
        self.groups += 1;
        self.transaction.add(transaction);
    }

    /// Ten times the mean number of entries in a group.
    #[must_use]
    pub fn mean_group_tenths(&self) -> u64 {
        self.saved
            .saturating_mul(10)
            .checked_div(self.groups)
            .unwrap_or(0)
    }
}
