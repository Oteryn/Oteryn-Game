use super::MAX_TRACKED;
use std::{collections::VecDeque, num::NonZeroU32, ops::Deref, sync::Arc};

const MAX_STAGED_ALERTS: usize = 16_384;

#[derive(Debug, Clone, Copy)]
pub struct DropAlert {
    pub item: u32,
    pub race: Option<NonZeroU32>,
}

#[derive(Debug, Clone, Default)]
pub struct DropAlerts {
    ready: VecDeque<DropAlert>,
    staged: Arc<VecDeque<DropAlert>>,
    replaying: bool,
}

impl DropAlerts {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn take_batch(&mut self) -> VecDeque<DropAlert> {
        let batch = std::mem::take(&mut self.ready);
        if !self.staged.is_empty() {
            let next = MAX_TRACKED.min(self.staged.len());
            self.ready
                .extend(Arc::make_mut(&mut self.staged).drain(..next));
        }
        self.replaying = !self.ready.is_empty();
        batch
    }

    pub(in crate::analyser) fn live(&mut self, item: u32, race: Option<NonZeroU32>) {
        if self.replaying {
            self.replay(&[item], race, 1);
        } else {
            if self.ready.len() == MAX_TRACKED {
                self.ready.pop_front();
            }
            self.ready.push_back(DropAlert { item, race });
        }
    }

    pub(super) fn replay(&mut self, items: &[u32], race: Option<NonZeroU32>, corpses: u64) {
        // Keep 128 alerts ready and at most 16,384 staged; at capacity, preserve the oldest undelivered alerts.
        let ready_space = MAX_TRACKED - self.ready.len();
        let staged_space = MAX_STAGED_ALERTS - self.staged.len();
        let count = usize::try_from(corpses)
            .unwrap_or(usize::MAX)
            .saturating_mul(items.len());
        let mut alerts = items.iter().cycle().map(|&item| DropAlert { item, race });
        self.ready
            .extend(alerts.by_ref().take(ready_space.min(count)));
        let to_stage = count.saturating_sub(ready_space).min(staged_space);
        if to_stage > 0 {
            Arc::make_mut(&mut self.staged).extend(alerts.take(to_stage));
        }
        self.replaying = true;
    }
}

impl Deref for DropAlerts {
    type Target = VecDeque<DropAlert>;

    fn deref(&self) -> &Self::Target {
        &self.ready
    }
}
