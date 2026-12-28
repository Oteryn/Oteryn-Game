//! Counts per UTC minute of what is too frequent for an event of its own: the loot that kills
//! dropped, taken or not, and the kills. The publisher takes the minutes that are over.

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::tally::{
    MAX_COUNTS, MAX_KEY_BYTES,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::tally::Counted;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::tally::Tally;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::tally::Closed;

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
