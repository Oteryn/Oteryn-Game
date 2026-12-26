//! Core part of `gameplay_transport::timed_item_save`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::timed_item::ItemClock;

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
