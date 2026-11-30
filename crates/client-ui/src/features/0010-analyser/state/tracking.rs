//! Local tracker selection over confirmed drop facts; recent entries have bounded retention.
use super::Panel;
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write,
    num::NonZeroU32,
    time::Duration,
};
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
#[derive(Debug, Clone, Copy)]
pub struct DropAlert {
    pub item: u32,
    pub race: Option<NonZeroU32>,
}

#[derive(Debug, Clone)]
pub struct PendingDropGroup {
    pub(super) receipt: u64,
    pub(super) received_at: Duration,
    pub(super) threshold: u64,
    pub(super) race: Option<NonZeroU32>,
    pub(super) items: Vec<u32>,
    // The screenshot counter tracks corpses, including those with more than one tracked item.
    pub(super) counted: bool,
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
    if panel.pending_drop_values.remove(&item).is_some() {
        panel.pending_drop_groups.retain_mut(|group| {
            group.items.retain(|id| *id != item);
            !group.items.is_empty()
        });
    }
    panel.auto_tracked.remove(&item);
    select_confirmed(panel, item, tracked)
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
/// A catalogue reply can arrive after the loot fact; retain the threshold for that drop.
pub(super) fn check_value(panel: &mut Panel, item: u32, threshold: u64) {
    if threshold == 0
        || panel.loot_tracked.contains(&item)
        || panel.loot_tracked.len() >= MAX_TRACKED
    {
        return;
    }
    if panel.item_info.contains_key(&item) {
        if confirmed_value(panel, item).is_some_and(|value| value >= threshold) {
            panel.loot_tracked.insert(item);
            panel.auto_tracked.insert(item);
        }
    } else if let Some(previous) = panel.pending_drop_values.get_mut(&item) {
        // The minimum determines whether the item type gets selected. Each receipt keeps its threshold.
        *previous = (*previous).min(threshold);
    } else if panel.pending_drop_values.len() < super::state::items::MAX_ITEM_DETAILS {
        panel.pending_drop_values.insert(item, threshold);
    }
}

fn confirmed_value(panel: &Panel, item: u32) -> Option<u64> {
    let info = panel.item_info.get(&item)?;
    if info.coin_worth > 0 {
        Some(info.coin_worth)
    } else {
        panel.loot_unit_value(item)
    }
}

pub(super) fn queue_alert(alerts: &mut VecDeque<DropAlert>, item: u32, race: Option<NonZeroU32>) {
    if alerts.len() == MAX_TRACKED {
        alerts.pop_front();
    }
    alerts.push_back(DropAlert { item, race });
}

pub(super) fn resolve_pending(panel: &mut Panel) {
    let now = panel.clock.elapsed();
    let mut deadlines = BTreeMap::new();
    let mut groups = std::mem::take(&mut panel.pending_drop_groups);
    groups.retain_mut(|group| {
        let deadline = group.received_at.saturating_add(TRACKED_DROP_LIFETIME);
        group.items.retain(|&item| {
            if panel.auto_tracked.contains(&item)
                && confirmed_value(panel, item).is_some_and(|value| value >= group.threshold)
            {
                // Stamp expired rows too, so they do not return as recent tracked drops.
                deadlines.insert((group.receipt, item), deadline);
                if now < deadline {
                    if !group.counted {
                        panel.tracked_loot_receipts = panel.tracked_loot_receipts.saturating_add(1);
                        group.counted = true;
                    }
                    queue_alert(&mut panel.pending_drop_alerts, item, group.race);
                }
                return false;
            }
            panel.pending_drop_values.contains_key(&item)
        });
        !group.items.is_empty()
    });
    panel.pending_drop_groups = groups;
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
    if panel.omitted_items != 0 {
        let _ = lwrite!(text, "Unlisted item quantity: {}\r\n", panel.omitted_items);
    }
    if let Some(feedback) = panel.feedback {
        text.push_str(feedback);
    }
    text
}
