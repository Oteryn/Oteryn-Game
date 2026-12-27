//! Counts per UTC minute of what is too frequent for an event of its own: the loot that kills
//! dropped, taken or not, and the kills. The publisher takes the minutes that are over.
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

const MINUTE_MS: u64 = 60_000;
/// The most different counts in memory. About two minutes of a full Channel are less.
const MAX_COUNTS: usize = 4096;
/// The longest content key of the spool contract.
const MAX_KEY_BYTES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Counted {
    Kill { creature: String },
    Loot { creature: String, item: String },
}

impl Counted {
    fn has_valid_keys(&self) -> bool {
        let valid = |key: &String| (1..=MAX_KEY_BYTES).contains(&key.len());
        match self {
            Self::Kill { creature } => valid(creature),
            Self::Loot { creature, item } => valid(creature) && valid(item),
        }
    }
}

/// One count that is over. `minute_ms` is the start of its minute.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Closed {
    pub(super) minute_ms: u64,
    pub(super) counted: Counted,
    pub(super) count: u64,
}

#[derive(Default)]
struct Minutes {
    open: BTreeMap<(u64, Counted), u64>,
    /// No earlier minute takes a count any more. A clock that goes back does not open one again.
    from: u64,
}

#[derive(Default)]
pub(super) struct Tally(Mutex<Minutes>);

impl Tally {
    /// `false`: the count is lost, and the caller reports that.
    pub(super) fn add(&self, now_ms: u64, counted: Counted, count: u64) -> bool {
        if count == 0 {
            return true;
        }
        if !counted.has_valid_keys() {
            return false;
        }
        let mut minutes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = ((now_ms / MINUTE_MS).max(minutes.from), counted);
        if let Some(sum) = minutes.open.get_mut(&key) {
            *sum = sum.saturating_add(count);
            return true;
        }
        if minutes.open.len() >= MAX_COUNTS {
            return false;
        }
        minutes.open.insert(key, count);
        true
    }

    /// The counts of the minutes before `now_ms`, each of them once. `None`: all of them, because
    /// nobody counts any more.
    pub(super) fn take_closed(&self, now_ms: Option<u64>) -> Vec<Closed> {
        let mut minutes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut closed = std::mem::take(&mut minutes.open);
        if let Some(now_ms) = now_ms {
            let minute = (now_ms / MINUTE_MS).max(minutes.from);
            // A kill sorts first, and no key is empty.
            let first = Counted::Kill {
                creature: String::new(),
            };
            minutes.open = closed.split_off(&(minute, first));
            minutes.from = minute;
        }
        closed
            .into_iter()
            .map(|((minute, counted), count)| Closed {
                minute_ms: minute.saturating_mul(MINUTE_MS),
                counted,
                count,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loot(item: &str) -> Counted {
        Counted::Loot {
            creature: "oteryn:creature.rat".into(),
            item: item.into(),
        }
    }

    fn closed(minute_ms: u64, counted: Counted, count: u64) -> Closed {
        Closed {
            minute_ms,
            counted,
            count,
        }
    }

    #[test]
    fn a_minute_is_summed_and_closes_once() {
        let kill = Counted::Kill {
            creature: "oteryn:creature.rat".into(),
        };
        let tally = Tally::default();
        assert!(tally.add(60_000, loot("gold"), 3));
        assert!(tally.add(119_999, loot("gold"), 4));
        assert!(tally.add(90_000, kill.clone(), 1));
        assert!(tally.add(120_000, loot("gold"), 5));
        assert_eq!(
            tally.take_closed(Some(119_999)),
            [],
            "the minute is not over"
        );
        assert_eq!(
            tally.take_closed(Some(120_000)),
            [closed(60_000, kill, 1), closed(60_000, loot("gold"), 7),]
        );
        // The clock went back. The minute that was sent does not open again.
        assert!(tally.add(61_000, loot("gold"), 1));
        assert_eq!(tally.take_closed(Some(61_000)), []);
        assert_eq!(
            tally.take_closed(None),
            [closed(120_000, loot("gold"), 6)],
            "the end takes the open minute"
        );
        assert_eq!(tally.take_closed(None), []);
    }

    #[test]
    fn the_counts_are_bounded_and_a_lost_one_is_told() {
        let tally = Tally::default();
        for item in 0..MAX_COUNTS {
            assert!(tally.add(0, loot(&item.to_string()), 1));
        }
        assert!(!tally.add(0, loot("one more"), 1));
        assert!(tally.add(0, loot("0"), 1), "a known one still counts");
        assert!(!tally.add(0, loot(""), 1));
        assert!(!tally.add(0, loot(&"k".repeat(MAX_KEY_BYTES + 1)), 1));
        assert_eq!(tally.take_closed(None).len(), MAX_COUNTS);
    }
}
