//! How the background save keeps up, in numbers: no name, no Character and no item.
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::Instant;

/// Durations as counts, each rounded down by 3 percent at most, so a minute with a million of
/// them takes no more memory than one with a thousand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spread {
    counts: BTreeMap<u64, u64>,
    total: u64,
}

impl Spread {
    fn add(&mut self, value: Duration) {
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
}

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
    pub(super) const fn new(since: Instant) -> Self {
        Self {
            since,
            produced: 0,
            saved: 0,
            groups: 0,
            lag: Spread {
                counts: BTreeMap::new(),
                total: 0,
            },
            transaction: Spread {
                counts: BTreeMap::new(),
                total: 0,
            },
            oldest: Duration::ZERO,
        }
    }

    /// A save was committed at `now`, with entries from these moments.
    pub(super) fn group(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_figures_of_two_groups() {
        let start = Instant::now();
        let mut figures = Figures::new(start);
        assert_eq!(figures.mean_group_tenths(), 0);
        assert_eq!(figures.lag.percentile(99), Duration::ZERO);
        let now = start + Duration::from_secs(4);
        let two = [start, start + Duration::from_secs(3)];
        figures.group(now, two.into_iter(), Duration::from_micros(40));
        figures.group(now, [now].into_iter(), Duration::from_micros(1_000));
        assert_eq!((figures.saved, figures.groups), (3, 2));
        assert_eq!(figures.mean_group_tenths(), 15);
        assert_eq!(
            figures.transaction.percentile(50),
            Duration::from_micros(40)
        );
        let close = |found: Duration, wanted: Duration| {
            found <= wanted && wanted - found <= wanted.mul_f64(0.032)
        };
        assert!(close(
            figures.transaction.percentile(99),
            Duration::from_millis(1)
        ));
        assert!(close(figures.lag.percentile(50), Duration::from_secs(1)));
        assert!(close(figures.lag.percentile(99), Duration::from_secs(4)));
    }
}
