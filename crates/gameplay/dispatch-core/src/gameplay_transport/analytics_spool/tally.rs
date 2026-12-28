//! Core part of `gameplay_transport::analytics_spool::tally`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::PoisonError;

const MINUTE_MS: u64 = 60_000;

/// The most different counts in memory. About two minutes of a full Channel are less.
pub const MAX_COUNTS: usize = 4096;

/// The longest content key of the spool contract.
pub const MAX_KEY_BYTES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Counted {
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
pub struct Closed {
    pub minute_ms: u64,
    pub counted: Counted,
    pub count: u64,
}

#[derive(Default)]
pub struct Minutes {
    open: BTreeMap<(u64, Counted), u64>,
    /// No earlier minute takes a count any more. A clock that goes back does not open one again.
    from: u64,
}

#[derive(Default)]
pub struct Tally(Mutex<Minutes>);

impl Tally {
    /// `false`: the count is lost, and the caller reports that.
    pub fn add(&self, now_ms: u64, counted: Counted, count: u64) -> bool {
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
    pub fn take_closed(&self, now_ms: Option<u64>) -> Vec<Closed> {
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
