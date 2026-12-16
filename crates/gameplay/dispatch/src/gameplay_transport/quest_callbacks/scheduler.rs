//! Channel-local delayed quest effects. The source-owner loop supplies monotonic time
//! and applies each due event under the existing runtime turn.

const ADD_EVENT_MIN_DELAY_MS: u32 = 100;

pub(super) fn add_event_deadline(now_us: u64, delay_ms: u32) -> Option<u64> {
    now_us.checked_add(u64::from(delay_ms.max(ADD_EVENT_MIN_DELAY_MS)) * 1000)
}

struct Scheduled<T> {
    due_us: u64,
    event: T,
}

pub(super) struct QuestScheduler<T> {
    pending: Vec<Scheduled<T>>,
}

impl<T> Default for QuestScheduler<T> {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
        }
    }
}

impl<T> QuestScheduler<T> {
    pub(super) fn len(&self) -> usize {
        self.pending.len()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &T> {
        self.pending.iter().map(|entry| &entry.event)
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.pending.iter_mut().map(|entry| &mut entry.event)
    }

    /// Reserve before committing the source interaction.
    pub(super) fn try_reserve_one(&mut self) -> Result<(), std::collections::TryReserveError> {
        self.pending.try_reserve(1)
    }

    pub(super) fn enqueue(&mut self, due_us: u64, event: T) {
        self.pending.push(Scheduled { due_us, event });
    }

    pub(super) fn expedite(&mut self, due_us: u64, mut matches: impl FnMut(&T) -> bool) {
        for entry in &mut self.pending {
            if matches(&entry.event) {
                entry.due_us = entry.due_us.min(due_us);
            }
        }
    }

    pub(super) fn next_due_us(&self) -> Option<u64> {
        self.pending.iter().map(|entry| entry.due_us).min()
    }

    pub(super) fn cancel_where(&mut self, mut cancel: impl FnMut(&T) -> bool) {
        self.pending.retain(|entry| !cancel(&entry.event));
    }

    /// Cancel stale occurrences and fire current due effects in deadline order.
    /// A due event is consumed unless the effect owner supplies a follow-up
    /// deadline, which is eligible on the next owner turn.
    pub(super) fn run_due(
        &mut self,
        now_us: u64,
        mut is_current: impl FnMut(&T) -> bool,
        mut fire: impl FnMut(u64, &mut T) -> Option<u64>,
    ) {
        self.pending.sort_by_key(|entry| entry.due_us);
        self.pending.retain_mut(|entry| {
            if !is_current(&entry.event) {
                return false;
            }
            if entry.due_us > now_us {
                return true;
            }
            let Some(due_us) = fire(entry.due_us, &mut entry.event) else {
                return false;
            };
            entry.due_us = due_us;
            true
        });
    }
}

#[cfg(test)]
mod tests;
