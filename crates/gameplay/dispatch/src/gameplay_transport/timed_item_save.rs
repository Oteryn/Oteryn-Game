//! The time that worn items were used up, in the list of the Channel (channel memory save design
//! 8.4). The clock of the wear is right in memory at any moment. Each round of the saver takes what
//! ran since the last mark, so a crash gives back no more than one round. Without a list, and for
//! what the list does not take, the clock saves by itself once a minute.
use super::ComposedFreshAdmission;
use super::channel_journal::{ChannelJournal, NotRecorded};
use super::timed_item::ItemClock;
use super::timed_item_clock::clock_ms;
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_timed_runtime::WornTime;

/// A mark each save, but not when two rounds follow each other at once. With the 5 seconds of a
/// round this stays below the 10 seconds that a crash may cost.
const MARK_AFTER_MS: u64 = 4_000;

impl ItemClock {
    #[cfg(test)]
    fn unsaved_ms(&self, now: u64) -> Option<u64> {
        self.unsaved_after(now, MARK_AFTER_MS)
    }

    /// The time that the list takes now. The end of an item belongs to the clock, which changes
    /// or burns it, and a request of the clock that waits settles its own time.
    fn unsaved_after(&self, now: u64, least_ms: u64) -> Option<u64> {
        let elapsed = now.saturating_sub(self.at_ms);
        (!self.retired
            && self.pending.is_none()
            && elapsed >= least_ms
            && self.deadline_ms.is_some_and(|deadline| now < deadline))
        .then_some(elapsed)
    }

    /// Whether wear up to now is not in the list, which a save of everything must not hide: a
    /// request of the clock waits, or the clock has not ended the item yet.
    fn owes(&self, now: u64) -> bool {
        !self.retired && (self.pending.is_some() || self.deadline_ms.is_some() && now > self.at_ms)
    }

    /// What an item that is taken off now was worn since the last mark, and what it has left.
    /// `None` when that is for the clock, as in [`Self::unsaved_after`].
    pub(super) fn last_wear(&self, now: u64) -> Option<(u64, u64)> {
        let left = self
            .deadline_ms?
            .checked_sub(now)
            .filter(|left| *left > 0)?;
        (!self.retired && self.pending.is_none()).then(|| (now.saturating_sub(self.at_ms), left))
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The wear of every player here, for one round of the saver.
    pub(super) async fn record_everybody_s_wear(&self, journal: &ChannelJournal) {
        let mut clocks = self.states.timed_items.sessions.lock().await;
        let now = clock_ms(self);
        // The save of everything takes the time of a moment too.
        let least_ms = if journal.wants_values() {
            1
        } else {
            MARK_AFTER_MS
        };
        for (session, clock) in clocks.iter_mut() {
            let known = self.states.last_positions.listed(*session);
            let known = known.or_else(|| journal.session_of(*session));
            let Some(fence) = clock
                .listed
                .filter(|fence| known == Some(SaveSession::of(fence)))
            else {
                if clock.items.values().any(|lane| lane.owes(now)) {
                    journal.values_left_out();
                }
                continue;
            };
            for (item, lane) in &mut clock.items {
                let (Some(elapsed_ms), Some(definition), Some(transaction)) = (
                    lane.unsaved_after(now, least_ms),
                    lane.runs_out.clone(),
                    super::channel_journal::new_id(),
                ) else {
                    if lane.owes(now) {
                        journal.values_left_out();
                    }
                    continue;
                };
                let time = WornTime {
                    transaction,
                    item: *item,
                    definition,
                    elapsed_ms,
                };
                // What the list does not take now goes with the next round.
                match journal.record_beside(time.into_queued(&fence)) {
                    Ok(()) => lane.at_ms = now,
                    Err(NotRecorded::Ended) => {}
                    Err(_) => journal.values_left_out(),
                }
            }
            self.states
                .timed_items
                .weapon_charges
                .record(&fence, journal);
        }
        if self.states.timed_items.weapon_charges.any_spent() {
            journal.values_left_out();
        }
    }
}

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
