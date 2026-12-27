//! The time that worn items were used up, in the list of the Channel (channel memory save design
//! 8.4). The clock of the wear is right in memory at any moment. Each round of the saver takes what
//! ran since the last mark, so a crash gives back no more than one round. Without a list, and for
//! what the list does not take, the clock saves by itself once a minute.
#[cfg(test)]
#[allow(unused_imports)]
use super::timed_item::ItemClock;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    fn lane(at_ms: u64, deadline_ms: u64) -> ItemClock {
        ItemClock {
            at_ms,
            deadline_ms: Some(deadline_ms),
            ..ItemClock::default()
        }
    }

    #[test]
    fn a_mark_waits_for_its_time_and_leaves_the_end_to_the_clock() {
        assert_eq!(lane(1_000, 90_000).unsaved_ms(4_999), None);
        assert_eq!(lane(1_000, 90_000).unsaved_ms(5_000), Some(4_000));
        assert_eq!(lane(1_000, 90_000).unsaved_ms(89_999), Some(88_999));
        assert_eq!(lane(1_000, 90_000).unsaved_ms(90_000), None);
    }

    /// Marks and the last wear add up to the time that is gone, however short the wear was.
    #[test]
    fn what_is_taken_off_pays_from_the_last_mark() {
        assert_eq!(lane(1_000, 90_000).last_wear(1_000), Some((0, 89_000)));
        assert_eq!(lane(1_000, 90_000).last_wear(1_700), Some((700, 88_300)));
        assert_eq!(lane(1_000, 90_000).last_wear(89_999), Some((88_999, 1)));
        assert_eq!(lane(1_000, 90_000).last_wear(90_000), None);
        assert_eq!(ItemClock::default().last_wear(1_000), None);
    }

    /// A save of everything says so when it goes past wear: an item that the clock has not ended
    /// yet, or one that a request of the clock holds.
    #[test]
    fn wear_that_no_mark_takes_is_still_owed() {
        assert!(!lane(1_000, 90_000).owes(1_000));
        assert!(lane(1_000, 90_000).owes(1_001));
        assert!(lane(1_000, 90_000).owes(90_000));
        assert!(!ItemClock::default().owes(20_000));
        let ended = ItemClock {
            retired: true,
            ..lane(0, 90_000)
        };
        assert!(!ended.owes(20_000));
    }

    #[test]
    fn an_item_that_has_ended_or_has_no_time_has_no_mark() {
        let ended = ItemClock {
            retired: true,
            ..lane(0, 90_000)
        };
        assert_eq!(ended.unsaved_ms(20_000), None);
        assert_eq!(ended.last_wear(20_000), None);
        assert_eq!(ItemClock::default().unsaved_ms(20_000), None);
    }
}
