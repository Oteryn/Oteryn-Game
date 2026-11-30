//! Bounded in-memory retention of deferred loot receipts.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::NonZeroU32,
    sync::Arc,
};

use super::{MAX_RECENT, PendingDropGroup};
use crate::analyser::state::items::MAX_ITEM_DETAILS;

#[derive(Debug, Clone, Default)]
pub struct PendingDropGroups(Arc<Receipts>);

#[derive(Debug, Clone, Default)]
pub(super) struct Receipts {
    pub(super) recent: VecDeque<PendingDropGroup>,
    pub(super) overflow: VecDeque<(OverflowGroup, ReceiptCount)>,
    pub(super) fallback: BTreeMap<u32, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OverflowGroup {
    pub(super) items: Vec<u32>,
    pub(super) threshold: u64,
    pub(super) counted: bool,
    pub(super) race: Option<NonZeroU32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReceiptCount {
    pub(super) oldest: u64,
    pub(super) corpses: u64,
}

impl PendingDropGroups {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(in crate::analyser) fn is_empty(&self) -> bool {
        self.0.recent.is_empty() && self.0.overflow.is_empty() && self.0.fallback.is_empty()
    }

    pub(super) fn receipts_mut(&mut self) -> &mut Receipts {
        Arc::make_mut(&mut self.0)
    }

    pub(in crate::analyser) fn push(&mut self, group: PendingDropGroup) {
        let receipts = self.receipts_mut();
        if receipts.recent.len() == MAX_RECENT
            && let Some(evicted) = receipts.recent.pop_front()
        {
            receipts.fold_evicted(evicted);
        }
        receipts.recent.push_back(group);
    }

    pub(super) fn remove_item(&mut self, item: u32) {
        if self.is_empty() {
            return;
        }
        let receipts = self.receipts_mut();
        receipts.fallback.remove(&item);
        receipts.recent.retain_mut(|group| {
            group.items.retain(|id| *id != item);
            !group.items.is_empty()
        });
        for (mut group, count) in std::mem::take(&mut receipts.overflow) {
            group.items.retain(|id| *id != item);
            if !group.items.is_empty() && !merge_tail(&mut receipts.overflow, &group, count) {
                receipts.overflow.push_back((group, count));
            }
        }
    }
}

impl Receipts {
    fn fold_evicted(&mut self, evicted: PendingDropGroup) {
        let mut items = evicted.items;
        let mut seen = BTreeSet::new();
        items.retain(|&item| seen.insert(item));
        let group = OverflowGroup {
            items,
            threshold: evicted.threshold,
            counted: evicted.counted,
            race: evicted.race,
        };
        let count = ReceiptCount {
            oldest: evicted.receipt,
            corpses: 1,
        };
        if self.fallback.is_empty() {
            if merge_tail(&mut self.overflow, &group, count) {
                return;
            }
            if self.overflow.len() < MAX_ITEM_DETAILS {
                self.overflow.push_back((group, count));
                return;
            }
        }
        // Once the run cap is reached, keep bounded minimum thresholds between older runs and recent receipts.
        if group.threshold != 0 {
            for item in group.items {
                if let Some(minimum) = self.fallback.get_mut(&item) {
                    *minimum = (*minimum).min(group.threshold);
                } else if self.fallback.len() < MAX_ITEM_DETAILS {
                    self.fallback.insert(item, group.threshold);
                }
            }
        }
    }
}

fn merge_tail(
    runs: &mut VecDeque<(OverflowGroup, ReceiptCount)>,
    group: &OverflowGroup,
    count: ReceiptCount,
) -> bool {
    if let Some((previous, total)) = runs.back_mut()
        && previous == group
        && total.oldest.saturating_add(total.corpses) == count.oldest
    {
        total.corpses = total.corpses.saturating_add(count.corpses);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{MAX_RECENT, OverflowGroup, ReceiptCount};
    use crate::analyser::{Panel, protocol};
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    #[test]
    fn closed_panel_snapshot_shares_recent_and_overflow_item_vectors() -> Result<(), &'static str> {
        let mut panel = Panel {
            selected: true,
            auto_track_value: 1,
            ..Default::default()
        };
        let drop = protocol::AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![AnalyserItemCount {
                item_type: NonZeroU32::MIN,
                count: NonZeroU16::MIN,
            }],
            gold: 1,
        };
        for seconds in 0..=MAX_RECENT as u64 {
            protocol::apply_at(&mut panel, std::slice::from_ref(&drop), seconds);
        }
        let snapshot = panel.clone();
        assert!(!snapshot.open);
        let item_storage = |panel: &Panel| {
            let groups = &panel.pending_drop_groups.0;
            Ok::<_, &'static str>((
                groups
                    .recent
                    .front()
                    .ok_or("recent receipt")?
                    .items
                    .as_ptr(),
                groups
                    .overflow
                    .front()
                    .ok_or("overflow receipt")?
                    .0
                    .items
                    .as_ptr(),
            ))
        };
        assert_eq!(item_storage(&snapshot)?, item_storage(&panel)?);
        Ok(())
    }

    #[test]
    fn overflow_folds_1023_gold_receipts_into_one_entry() -> Result<(), &'static str> {
        let gold = NonZeroU32::new(3031).ok_or("gold coin")?;
        let race = Some(NonZeroU32::MIN);
        let gold_drop = protocol::AnalyserFact::KillLoot {
            race,
            corpse_items: vec![AnalyserItemCount {
                item_type: gold,
                count: NonZeroU16::MIN,
            }],
            gold: 1,
        };
        let mut panel = Panel {
            selected: true,
            auto_track_value: 1,
            ..Default::default()
        };
        let total = MAX_RECENT as u64 + 1023;
        for seconds in 0..total {
            protocol::apply_at(&mut panel, std::slice::from_ref(&gold_drop), seconds);
        }
        let groups = &panel.pending_drop_groups.0;
        assert_eq!(groups.recent.len(), MAX_RECENT);
        assert_eq!(groups.overflow.len(), 1);
        assert_eq!(
            groups.overflow.front(),
            Some(&(
                OverflowGroup {
                    items: vec![gold.get()],
                    threshold: 1,
                    counted: false,
                    race,
                },
                ReceiptCount {
                    oldest: 1,
                    corpses: 1023,
                }
            ))
        );
        assert_eq!(panel.tracked_loot_receipts, 0);

        assert!(protocol::catalogue_request(&mut panel).is_some());
        let reply = GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                item_type: gold.get(),
                name: "Gold coin".into(),
                coin_worth: 1,
            }])?,
        };
        assert!(protocol::catalogue_result(&mut panel, &reply));
        assert_eq!(panel.tracked_loot_receipts, total);
        assert!(panel.pending_drop_groups.0.overflow.is_empty());
        assert!(panel.pending_drop_groups.0.recent.is_empty());
        Ok(())
    }
}
