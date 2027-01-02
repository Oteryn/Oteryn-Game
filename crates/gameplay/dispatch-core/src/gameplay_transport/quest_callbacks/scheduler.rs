//! Core part of `gameplay_transport::quest_callbacks::scheduler`, moved unchanged from `oteryn-gameplay-dispatch`.

/// A parked event is never due on its own.
const PARKED_US: u64 = u64::MAX;

pub struct Scheduled<T> {
    due_us: u64,
    pub event: T,
}

pub struct QuestScheduler<T> {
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
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.pending.iter().map(|entry| &entry.event)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.pending.iter_mut().map(|entry| &mut entry.event)
    }

    /// Reserve before committing the source interaction.
    pub fn try_reserve_one(&mut self) -> Result<(), std::collections::TryReserveError> {
        self.pending.try_reserve(1)
    }

    pub fn enqueue(&mut self, due_us: u64, event: T) {
        self.pending.push(Scheduled { due_us, event });
    }

    pub fn expedite(&mut self, due_us: u64, mut matches: impl FnMut(&T) -> bool) {
        for entry in &mut self.pending {
            if matches(&entry.event) {
                entry.due_us = entry.due_us.min(due_us);
            }
        }
    }

    /// Hold an event without a deadline until [`Self::reschedule_first`] arms it.
    pub fn enqueue_parked(&mut self, event: T) {
        self.enqueue(PARKED_US, event);
    }

    /// Update the first matching event; a returned deadline arms it.
    /// Reports whether an event matched.
    pub fn reschedule_first(
        &mut self,
        mut matches: impl FnMut(&T) -> bool,
        update: impl FnOnce(&mut T) -> Option<u64>,
    ) -> bool {
        let Some(entry) = self.pending.iter_mut().find(|entry| matches(&entry.event)) else {
            return false;
        };
        if let Some(due_us) = update(&mut entry.event) {
            entry.due_us = due_us;
        }
        true
    }

    pub fn next_due_us(&self) -> Option<u64> {
        self.pending
            .iter()
            .map(|entry| entry.due_us)
            .filter(|due| *due != PARKED_US)
            .min()
    }

    pub fn cancel_where(&mut self, mut cancel: impl FnMut(&T) -> bool) {
        self.pending.retain(|entry| !cancel(&entry.event));
    }

    /// Cancel stale occurrences and fire current due effects in deadline order.
    /// A due event is consumed unless the effect owner supplies a follow-up
    /// deadline, which is eligible on the next owner turn.
    pub fn run_due(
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
