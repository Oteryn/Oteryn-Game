use super::{DropAlert, MAX_DEFERRED_RECEIPTS, MAX_TRACKED};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

// One complete FIFO flush can report every selected item in every retained receipt.
const MAX_ALERT_DETAILS: usize = (MAX_DEFERRED_RECEIPTS + 1) * MAX_TRACKED;

#[derive(Debug, Clone, Default)]
pub struct DropAlerts {
    entries: Arc<VecDeque<DropAlert>>,
    // At sustained overload, account for every additional alert in a single tail batch.
    additional: u64,
    dismissals: Option<Weak<dyn AsRef<AtomicU64> + Send + Sync>>,
    epoch: u64,
}

impl DropAlerts {
    pub fn bind_dismissals(&mut self, source: Weak<dyn AsRef<AtomicU64> + Send + Sync>) {
        self.dismissals = Some(source);
        self.epoch();
    }

    pub(super) fn epoch(&mut self) -> u64 {
        if let Some(source) = self.dismissals.as_ref().and_then(Weak::upgrade) {
            let epoch = AsRef::<AtomicU64>::as_ref(&*source).load(Ordering::Relaxed);
            if epoch != self.epoch {
                self.clear();
                self.epoch = epoch;
            }
        }
        self.epoch
    }

    pub(super) fn push(&mut self, epoch: u64, alert: DropAlert) {
        if epoch != self.epoch() {
            return;
        }
        if self.entries.len() == MAX_ALERT_DETAILS || self.additional != 0 {
            self.additional = self.additional.saturating_add(1);
        } else {
            Arc::make_mut(&mut self.entries).push_back(alert);
        }
    }

    pub fn take_batch(&mut self, limit: usize) -> (Vec<DropAlert>, u64) {
        self.epoch();
        let count = limit.min(self.entries.len());
        let alerts = if count == 0 {
            Vec::new()
        } else {
            Arc::make_mut(&mut self.entries).drain(..count).collect()
        };
        let additional = if count < limit {
            std::mem::take(&mut self.additional)
        } else {
            0
        };
        (alerts, additional)
    }

    pub fn clear(&mut self) {
        self.entries = Arc::default();
        self.additional = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.additional == 0
    }

    pub fn front(&self) -> Option<&DropAlert> {
        self.entries.front()
    }

    pub fn iter(&self) -> impl Iterator<Item = &DropAlert> {
        self.entries.iter()
    }
}
