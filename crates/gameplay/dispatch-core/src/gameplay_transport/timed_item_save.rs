//! Core part of `gameplay_transport::timed_item_save`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::channel_journal::ChannelJournal;
use super::timed_item::ItemClock;
use super::timed_item_clock::clock_ms;
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_timed_runtime::WornTime;
use crate::gameplay_transport::AdmissionOwners;

/// A mark each save, but not when two rounds follow each other at once. With the 5 seconds of a
/// round this stays below the 10 seconds that a crash may cost.
const MARK_AFTER_MS: u64 = 4_000;

impl ItemClock {
    /// The time that the list takes now. The end of an item belongs to the clock, which changes
    /// or burns it, and a request of the clock that waits settles its own time.
    pub fn unsaved_ms(&self, now: u64) -> Option<u64> {
        let elapsed = now.saturating_sub(self.at_ms);
        (!self.retired
            && self.pending.is_none()
            && elapsed >= MARK_AFTER_MS
            && self.deadline_ms.is_some_and(|deadline| now < deadline))
        .then_some(elapsed)
    }

    /// What an item that is taken off now was worn since the last mark, and what it has left.
    /// `None` when that is for the clock, as in [`Self::unsaved_ms`].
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
        for (session, clock) in clocks.iter_mut() {
            let known = self.states.last_positions.listed(*session);
            let known = known.or_else(|| journal.session_of(*session));
            let Some(fence) = clock
                .listed
                .filter(|fence| known == Some(SaveSession::of(fence)))
            else {
                continue;
            };
            for (item, lane) in &mut clock.items {
                let (Some(elapsed_ms), Some(definition), Some(transaction)) = (
                    lane.unsaved_ms(now),
                    lane.runs_out.clone(),
                    super::channel_journal::new_id(),
                ) else {
                    continue;
                };
                let time = WornTime {
                    transaction,
                    item: *item,
                    definition,
                    elapsed_ms,
                };
                // What the list does not take now goes with the next round.
                if journal.record_beside(time.into_queued(&fence)).is_ok() {
                    lane.at_ms = now;
                }
            }
            self.states
                .timed_items
                .weapon_charges
                .record(&fence, journal);
        }
    }
}
