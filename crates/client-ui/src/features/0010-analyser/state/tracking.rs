//! Local tracker selection over confirmed drop facts; recent entries have bounded retention.
#[path = "pending_drops.rs"]
mod pending_drops;
pub use pending_drops::PendingDropGroups;
#[path = "drop_alerts.rs"]
mod drop_alerts;
pub use drop_alerts::{DropAlert, DropAlerts};

use super::{Panel, state::items::MAX_ITEM_DETAILS};
use std::{collections::BTreeMap, fmt::Write, num::NonZeroU32, time::Duration};
pub const MAX_TRACKED: usize = 128;
pub const MAX_RECENT: usize = 1024;
const TRACKED_DROP_LIFETIME: Duration = Duration::from_secs(60);
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drop {
    pub item: u32,
    pub race: Option<NonZeroU32>,
    pub count: u64,
    pub seconds: u64,
    receipt: u64,
    expires_at: Option<Duration>,
}
#[derive(Debug, Clone)]
pub struct PendingDropGroup {
    pub(super) receipt: u64,
    pub(super) received_at: Duration,
    pub(super) race: Option<NonZeroU32>,
    pub(super) items: Vec<PendingDropItem>,
    pub(super) threshold: u64,
    // The screenshot counter tracks corpses, including those with more than one tracked item.
    pub(super) counted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingDropItem {
    pub(super) id: u32,
    // Cached identities keep their qualification even if the loot price changes before replay.
    pub(super) qualifies: Option<bool>,
}

pub fn select(panel: &mut Panel, value: &str, tracked: bool) -> bool {
    let Some(item) = value.trim().parse::<u32>().ok().filter(|id| *id != 0) else {
        panel.feedback = Some(tr!("Enter an item number to track"));
        return false;
    };
    let loot = panel
        .reports
        .get(super::Tool::LootTracker.key())
        .map_or(&panel.loot, |report| &report.loot);
    if tracked && !loot.contains_key(&item) && !panel.item_info.contains_key(&item) {
        panel.feedback = Some(tr!(
            "Choose an item from confirmed loot or resolved item information"
        ));
        return false;
    }
    panel.pending_drop_values.remove(&item);
    panel.pending_drop_groups.remove_item(item);
    panel.auto_tracked.remove(&item);
    let selected = select_confirmed(panel, item, tracked);
    resolve_pending(panel);
    selected
}
/// Update the tracker for an item resolved by a confirmed catalogue or drop reply.
pub fn select_confirmed(panel: &mut Panel, item: u32, tracked: bool) -> bool {
    if item == 0 {
        return false;
    }
    if tracked {
        if panel.loot_tracked.len() >= MAX_TRACKED && !panel.loot_tracked.contains(&item) {
            panel.feedback = Some(tr!("Track up to 128 item types"));
            return false;
        }
        panel.loot_tracked.insert(item);
    } else {
        panel.loot_tracked.remove(&item);
    }
    panel.feedback = None;
    true
}
fn meets_threshold(panel: &Panel, item: u32, threshold: u64) -> bool {
    threshold != 0
        && panel.item_info.get(&item).is_some_and(|info| {
            let value = if info.coin_worth > 0 {
                Some(info.coin_worth)
            } else {
                panel.loot_unit_value(item)
            };
            value.is_some_and(|value| value >= threshold)
        })
}

fn try_auto_track(panel: &mut Panel, item: u32) -> bool {
    if panel.loot_tracked.contains(&item) || panel.loot_tracked.len() >= MAX_TRACKED {
        return false;
    }
    panel.loot_tracked.insert(item);
    panel.auto_tracked.insert(item);
    true
}

/// Record an item waiting for a catalogue value or an older auto-track decision.
pub(super) fn check_value(
    panel: &mut Panel,
    item: u32,
    threshold: u64,
    defer: bool,
) -> Option<PendingDropItem> {
    if panel.loot_tracked.contains(&item) {
        return None;
    }
    let unresolved = PendingDropItem {
        id: item,
        qualifies: None,
    };
    if panel.pending_drop_values.contains(&item) {
        return Some(unresolved);
    }
    if panel.loot_tracked.len() >= MAX_TRACKED {
        return None;
    }
    if panel.item_info.contains_key(&item) {
        let qualifies = meets_threshold(panel, item, threshold);
        if defer {
            return Some(PendingDropItem {
                id: item,
                qualifies: Some(qualifies),
            });
        }
        if qualifies {
            try_auto_track(panel, item);
        }
        return None;
    }
    if threshold == 0
        || panel.item_info.len() >= MAX_ITEM_DETAILS
        || panel.pending_drop_values.len() >= MAX_ITEM_DETAILS
    {
        return None;
    }
    panel.pending_drop_values.insert(item);
    Some(unresolved)
}

fn ready_prefix(panel: &Panel, items: &[PendingDropItem]) -> usize {
    items
        .iter()
        .take_while(|item| !panel.pending_drop_values.contains(&item.id))
        .count()
}

fn replay_items(
    panel: &mut Panel,
    items: &mut Vec<PendingDropItem>,
    ready: usize,
    threshold: u64,
) -> Vec<u32> {
    items
        .drain(..ready)
        .filter_map(|item| {
            let id = item.id;
            if panel.auto_tracked.contains(&id) {
                return Some(id);
            }
            let qualifies = item
                .qualifies
                .unwrap_or_else(|| meets_threshold(panel, id, threshold));
            (qualifies && try_auto_track(panel, id)).then_some(id)
        })
        .collect()
}

fn count_corpses(panel: &mut Panel, counted: &mut bool, corpses: u64) {
    if !*counted {
        panel.tracked_loot_receipts = panel.tracked_loot_receipts.saturating_add(corpses);
        *counted = true;
    }
}

fn replay_overflow(panel: &mut Panel, receipts: &mut pending_drops::Receipts) -> bool {
    while let Some((group, count)) = receipts.overflow.front_mut() {
        let ready = ready_prefix(panel, &group.items);
        if ready == 0 {
            return false;
        }
        if ready < group.items.len() && count.corpses > 1 {
            // Only the first corpse in a run can advance until its remaining items resolve.
            let (head, head_count) = (group.clone(), *count);
            count.oldest = count.oldest.saturating_add(1);
            count.corpses -= 1;
            receipts.overflow.push_front((
                head,
                pending_drops::ReceiptCount {
                    corpses: 1,
                    ..head_count
                },
            ));
            continue;
        }
        let qualifying = replay_items(panel, &mut group.items, ready, group.threshold);
        if !qualifying.is_empty() {
            count_corpses(panel, &mut group.counted, count.corpses);
            panel
                .pending_drop_alerts
                .replay(&qualifying, group.race, count.corpses);
        }
        if !group.items.is_empty() {
            return false;
        }
        receipts.overflow.pop_front();
    }
    true
}

pub(super) fn resolve_pending(panel: &mut Panel) {
    if panel.pending_drop_groups.is_empty() {
        return;
    }
    if panel.item_info.len() >= MAX_ITEM_DETAILS {
        // A full catalogue cannot resolve the remaining unknown values.
        panel.pending_drop_values.clear();
    }
    let mut groups = std::mem::take(&mut panel.pending_drop_groups);
    let receipts = groups.receipts_mut();
    let mut deadlines = BTreeMap::new();
    if replay_overflow(panel, receipts) {
        while let Some(group) = receipts.recent.front_mut() {
            let ready = ready_prefix(panel, &group.items);
            let qualifying = replay_items(panel, &mut group.items, ready, group.threshold);
            if !qualifying.is_empty() {
                count_corpses(panel, &mut group.counted, 1);
                panel.pending_drop_alerts.replay(&qualifying, group.race, 1);
                for item in qualifying {
                    deadlines.insert(
                        (group.receipt, item),
                        group.received_at.saturating_add(TRACKED_DROP_LIFETIME),
                    );
                }
            }
            if !group.items.is_empty() {
                break;
            }
            receipts.recent.pop_front();
        }
    }
    panel.pending_drop_groups = groups;
    if panel.pending_drop_groups.is_empty() {
        panel.pending_drop_values.clear();
    }
    if deadlines.is_empty() {
        return;
    }

    let reports = panel
        .reports
        .values_mut()
        .flat_map(|report| &mut report.loot_drops);
    for drop in panel.loot_drops.iter_mut().chain(reports) {
        if let Some(&deadline) = deadlines.get(&(drop.receipt, drop.item)) {
            drop.expires_at = Some(deadline);
        }
    }
}

pub(super) fn record(
    panel: &mut Panel,
    item: u32,
    count: u64,
    now: Duration,
    race: Option<NonZeroU32>,
    receipt: u64,
) {
    if panel.loot_drops.len() == MAX_RECENT {
        panel.loot_drops.pop_front();
        panel.omitted_drops = panel.omitted_drops.saturating_add(1);
    }
    panel.loot_drops.push_back(Drop {
        item,
        race,
        count,
        seconds: now.as_secs(),
        receipt,
        // Observed history predates tracking and remains available for later selection.
        expires_at: panel
            .loot_tracked
            .contains(&item)
            .then(|| now.saturating_add(TRACKED_DROP_LIFETIME)),
    });
}
pub fn text(panel: &Panel, now: Duration) -> String {
    let seconds = now.as_secs();
    let mut text = lfmt!(
        "Loot Tracker\r\nShowing {} · {} selected item types\r\nUse the item number field to track or untrack an item.\r\n",
        if panel.loot_only_tracked {
            tr!("tracked items")
        } else {
            tr!("all observed and tracked items")
        },
        panel.loot_tracked.len()
    );
    let _ = writeln!(
        text,
        "Auto-track at unit value: {} (0 disables)",
        panel.auto_track_value
    );
    let ids: std::collections::BTreeSet<_> = panel
        .loot
        .keys()
        .chain(panel.loot_tracked.iter())
        .copied()
        .collect();
    for item in ids {
        if panel.loot_only_tracked && !panel.loot_tracked.contains(&item) {
            continue;
        }
        let name = panel
            .item_info
            .get(&item)
            .map_or(tr!("Name unresolved"), |info| info.name.as_str());
        let marker = if panel.loot_tracked.contains(&item) {
            "tracked"
        } else {
            "observed"
        };
        let _ = write!(text, "\r\n#{item} {name} ({marker})");
        if let Some(row) = panel.loot.get(&item) {
            let _ = lwrite!(
                text,
                " · {} confirmed items\r\n{}\r\n",
                row.count,
                super::view::report_chart(panel, &row.history, seconds, super::Tool::LootTracker)
            );
        } else {
            text.push_str(tr!(" · no confirmed drops\r\n"));
        }
    }
    text.push_str(tr!("\r\nRecent confirmed drops · newest first\r\n"));
    let mut visible_drops = false;
    for drop in panel
        .loot_drops
        .iter()
        .rev()
        .filter(|drop| drop.expires_at.is_none_or(|expiry| now < expiry))
        .filter(|drop| !panel.loot_only_tracked || panel.loot_tracked.contains(&drop.item))
    {
        visible_drops = true;
        let _ = write!(
            text,
            "{} · {}\r\n",
            lfmt!("+{}s · #{} × {}\r\n", drop.seconds, drop.item, drop.count)
                .trim_end_matches("\r\n"),
            drop.race.map_or_else(
                || tr!("Creature (race unavailable)").to_owned(),
                |race| panel
                    .drop_race_names
                    .get(&race.get())
                    .cloned()
                    .unwrap_or_else(|| lfmt!("Creature race #{race}", race = race))
            )
        );
    }
    if panel.loot_drops.is_empty() {
        text.push_str(tr!("No drops received yet\r\n"));
    } else if !visible_drops {
        text.push_str(tr!("No recent drops match the tracked item selection\r\n"));
    }
    if panel.omitted_drops != 0 {
        let _ = lwrite!(
            text,
            "Earlier recent entries omitted: {}. Item counters and minute charts remain available.\r\n",
            panel.omitted_drops
        );
    }
    let missed_receipts = panel.pending_drop_groups.omitted();
    if missed_receipts != 0 {
        let _ = lwrite!(
            text,
            "Deferred tracker receipts omitted at the retention limit: {}\r\n",
            missed_receipts
        );
    }
    if panel.omitted_items != 0 {
        let _ = lwrite!(text, "Unlisted item quantity: {}\r\n", panel.omitted_items);
    }
    if let Some(feedback) = panel.feedback {
        text.push_str(feedback);
    }
    text
}
