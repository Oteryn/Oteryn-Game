//! Bounded in-memory retention of deferred loot receipts.

use std::{
    collections::{BTreeMap, VecDeque, btree_map::Entry},
    num::NonZeroU32,
};

use super::{MAX_RECENT, PendingDropGroup};
use crate::analyser::state::items::MAX_ITEM_DETAILS;

#[derive(Debug, Clone, Default)]
pub struct PendingDropGroups {
    pub(super) recent: VecDeque<PendingDropGroup>,
    overflow: BTreeMap<OverflowGroup, ReceiptCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct OverflowGroup {
    pub(super) items: Vec<u32>,
    pub(super) threshold: u64,
    pub(super) counted: bool,
    pub(super) race: Option<NonZeroU32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReceiptCount {
    oldest: u64,
    corpses: u64,
}

impl PendingDropGroups {
    pub fn clear(&mut self) {
        self.recent.clear();
        self.overflow.clear();
    }

    pub(super) fn push(
        &mut self,
        group: PendingDropGroup,
        pending_values: &mut BTreeMap<u32, Option<u64>>,
    ) {
        if self.recent.len() == MAX_RECENT
            && let Some(evicted) = self.recent.pop_front()
        {
            self.fold_evicted(evicted, pending_values);
        }
        self.recent.push_back(group);
    }

    fn fold_evicted(
        &mut self,
        evicted: PendingDropGroup,
        pending_values: &mut BTreeMap<u32, Option<u64>>,
    ) {
        let mut items = evicted.items;
        items.sort_unstable();
        items.dedup();
        let key = OverflowGroup {
            items,
            threshold: evicted.threshold,
            counted: evicted.counted,
            race: evicted.race,
        };
        let has_room = self.overflow.len() < MAX_ITEM_DETAILS;
        match self.overflow.entry(key) {
            Entry::Occupied(mut entry) => {
                let count = entry.get_mut();
                count.corpses = count.corpses.saturating_add(1);
            }
            Entry::Vacant(entry) if has_room => {
                entry.insert(ReceiptCount {
                    oldest: evicted.receipt,
                    corpses: 1,
                });
            }
            Entry::Vacant(entry) => {
                // Beyond the aggregate cap, keep only the lowest enabled threshold per item.
                let threshold = entry.key().threshold;
                if threshold != 0 {
                    for item in &entry.key().items {
                        if let Some(minimum) = pending_values.get_mut(item) {
                            *minimum = Some(minimum.map_or(threshold, |old| old.min(threshold)));
                        }
                    }
                }
            }
        }
    }

    pub(super) fn retain_overflow(
        &mut self,
        mut retain: impl FnMut(&mut OverflowGroup, u64) -> bool,
    ) {
        let mut groups: Vec<_> = std::mem::take(&mut self.overflow).into_iter().collect();
        groups.sort_unstable_by_key(|(_, count)| count.oldest);
        for (mut group, count) in groups {
            if retain(&mut group, count.corpses) {
                self.overflow
                    .entry(group)
                    .and_modify(|old| old.corpses = old.corpses.saturating_add(count.corpses))
                    .or_insert(count);
            }
        }
    }

    pub(super) fn remove_item(&mut self, item: u32) {
        self.retain_overflow(|group, _| {
            group.items.retain(|id| *id != item);
            !group.items.is_empty()
        });
        self.recent.retain_mut(|group| {
            group.items.retain(|id| *id != item);
            !group.items.is_empty()
        });
    }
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
        let groups = &panel.pending_drop_groups;
        assert_eq!(groups.recent.len(), MAX_RECENT);
        assert_eq!(groups.overflow.len(), 1);
        assert_eq!(
            groups.overflow.get(&OverflowGroup {
                items: vec![gold.get()],
                threshold: 1,
                counted: false,
                race,
            }),
            Some(&ReceiptCount {
                oldest: 1,
                corpses: 1023,
            })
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
        assert!(panel.pending_drop_groups.overflow.is_empty());
        assert!(panel.pending_drop_groups.recent.is_empty());
        Ok(())
    }
}
