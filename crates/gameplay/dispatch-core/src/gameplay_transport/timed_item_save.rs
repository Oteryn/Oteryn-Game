//! Core part of `gameplay_transport::timed_item_save`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::channel_journal::ChannelJournal;
use super::channel_journal::NotRecorded;
use super::timed_item::ItemClock;
use super::timed_item_clock::clock_ms;
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_timed_runtime::WornTime;
use crate::gameplay_transport::AdmissionOwners;

/// A mark each save, but not when two rounds follow each other at once. With the 5 seconds of a
/// round this stays below the 10 seconds that a crash may cost.
const MARK_AFTER_MS: u64 = 4_000;

impl ItemClock {
    #[cfg(any(test, feature = "test-support"))]
    pub fn unsaved_ms(&self, now: u64) -> Option<u64> {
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
    pub fn owes(&self, now: u64) -> bool {
        !self.retired && (self.pending.is_some() || self.deadline_ms.is_some() && now > self.at_ms)
    }

    /// What an item that is taken off now was worn since the last mark, and what it has left.
    /// `None` when that is for the clock, as in [`Self::unsaved_after`].
    pub fn last_wear(&self, now: u64) -> Option<(u64, u64)> {
        let left = self
            .deadline_ms?
            .checked_sub(now)
            .filter(|left| *left > 0)?;
        (!self.retired && self.pending.is_none()).then(|| (now.saturating_sub(self.at_ms), left))
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The wear of every player here, for one round of the saver.
    pub async fn record_everybody_s_wear(&self, journal: &ChannelJournal) {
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
