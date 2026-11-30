//! Bounded in-memory retention of deferred loot receipts.

use std::{
    collections::{BTreeSet, VecDeque},
    num::NonZeroU32,
    sync::Arc,
};

use super::{MAX_RECENT, PendingDropGroup, PendingDropItem};
use crate::analyser::state::items::MAX_ITEM_DETAILS;

#[derive(Debug, Clone, Default)]
pub struct PendingDropGroups(Arc<Receipts>);

#[derive(Debug, Clone, Default)]
pub(super) struct Receipts {
    pub(super) recent: VecDeque<PendingDropGroup>,
    pub(super) overflow: VecDeque<(OverflowGroup, ReceiptCount)>,
    omitted: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OverflowGroup {
    pub(super) items: Vec<PendingDropItem>,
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
        self.0.recent.is_empty() && self.0.overflow.is_empty()
    }

    pub(super) fn receipts_mut(&mut self) -> &mut Receipts {
        Arc::make_mut(&mut self.0)
    }

    pub(in crate::analyser) fn oldest_unresolved(&self, pending: &BTreeSet<u32>) -> Option<u32> {
        if pending.is_empty() {
            return None;
        }
        self.0
            .overflow
            .iter()
            .map(|(group, _)| &group.items)
            .chain(self.0.recent.iter().map(|group| &group.items))
            .flatten()
            .map(|item| item.id)
            .find(|item| pending.contains(item))
    }

    pub(super) fn omitted(&self) -> u64 {
        self.0.omitted
    }

    pub(in crate::analyser) fn push(&mut self, group: PendingDropGroup) -> bool {
        let receipts = self.receipts_mut();
        let omitted = receipts.recent.len() == MAX_RECENT
            && receipts
                .recent
                .pop_front()
                .is_some_and(|evicted| receipts.fold_evicted(evicted));
        receipts.recent.push_back(group);
        omitted
    }

    pub(super) fn remove_item(&mut self, item: u32) {
        if self.is_empty() {
            return;
        }
        let receipts = self.receipts_mut();
        receipts.recent.retain_mut(|group| {
            group.items.retain(|entry| entry.id != item);
            !group.items.is_empty()
        });
        for (mut group, count) in std::mem::take(&mut receipts.overflow) {
            group.items.retain(|entry| entry.id != item);
            if !group.items.is_empty() && !merge_tail(&mut receipts.overflow, &group, count) {
                receipts.overflow.push_back((group, count));
            }
        }
    }
}

impl Receipts {
    fn fold_evicted(&mut self, evicted: PendingDropGroup) -> bool {
        let mut items = evicted.items;
        let mut seen = BTreeSet::new();
        items.retain(|item| seen.insert(item.id));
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
        if merge_tail(&mut self.overflow, &group, count) {
            return false;
        }
        // Beyond the run cap, omit the oldest run and preserve the order and outcomes of retained receipts.
        let omitted = self.overflow.len() >= MAX_ITEM_DETAILS
            && self.overflow.pop_front().is_some_and(|(_, expired)| {
                self.omitted = self.omitted.saturating_add(expired.corpses);
                true
            });
        self.overflow.push_back((group, count));
        omitted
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
    use super::{MAX_RECENT, OverflowGroup, PendingDropItem, ReceiptCount};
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
                    items: vec![PendingDropItem {
                        id: gold.get(),
                        qualifies: None
                    }],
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
