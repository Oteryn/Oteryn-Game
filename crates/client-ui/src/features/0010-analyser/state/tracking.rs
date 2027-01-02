//! Local tracker selection over confirmed drop facts; recent entries have bounded retention.
#[path = "drop_alerts.rs"]
mod drop_alerts;
pub use drop_alerts::DropAlerts;

use super::Panel;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
    num::NonZeroU32,
    sync::Arc,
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
    received_at: Duration,
    expires_at: Option<Duration>,
}
#[derive(Debug, Clone, Copy)]
pub struct DropAlert {
    pub item: u32,
    pub race: Option<NonZeroU32>,
}

pub const MAX_DEFERRED_RECEIPTS: usize = 16_384;

#[derive(Debug, Clone, Default)]
pub struct DeferredReceipts(Arc<VecDeque<Receipt>>);

/// Deferred receipts omitted when the FIFO is full.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeferredReceiptOmissions(u64);

impl DeferredReceiptOmissions {
    pub fn clear(&mut self) {
        self.0 = 0;
    }

    pub fn count(&self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone)]
struct Receipt {
    sequence: u64,
    received_at: Duration,
    race: Option<NonZeroU32>,
    items: VecDeque<(u32, Qualification)>,
    personal: bool,
    counted: bool,
    alert_epoch: u64,
}

#[derive(Debug, Clone, Copy)]
enum Qualification {
    Earned,
    Known(bool),
    NeedsIdentity {
        threshold: u64,
        non_currency_qualifies: bool,
    },
}

impl Qualification {
    fn capture(panel: &Panel, item: u32) -> Self {
        if panel.loot_tracked.contains(&item) {
            return Self::Earned;
        }
        let threshold = panel.auto_track_value;
        if threshold == 0 {
            return Self::Known(false);
        }
        if let Some(info) = panel.item_info.get(&item) {
            let value = if info.coin_worth == 0 {
                panel.loot_unit_value(item)
            } else {
                Some(info.coin_worth)
            };
            return Self::Known(value.is_some_and(|value| value >= threshold));
        }
        Self::NeedsIdentity {
            threshold,
            non_currency_qualifies: panel
                .loot_prices
                .get(&item)
                .is_some_and(|price| *price >= threshold),
        }
    }

    fn qualifies(self, panel: &Panel, item: u32) -> Option<bool> {
        match self {
            Self::Earned => Some(true),
            Self::Known(qualifies) => Some(qualifies),
            Self::NeedsIdentity {
                threshold,
                non_currency_qualifies,
            } => {
                let info = panel.item_info.get(&item)?;
                Some(if info.coin_worth == 0 {
                    non_currency_qualifies
                } else {
                    info.coin_worth >= threshold
                })
            }
        }
    }
}

impl DeferredReceipts {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn missing_head_items<'a>(
        &'a self,
        panel: &'a Panel,
    ) -> impl Iterator<Item = u32> + 'a {
        self.0.front().into_iter().flat_map(|receipt| {
            receipt.items.iter().filter_map(|&(item, qualification)| {
                qualification
                    .qualifies(panel, item)
                    .is_none()
                    .then_some(item)
            })
        })
    }
}

pub(super) type TrackedEntries = BTreeSet<(u64, u32)>;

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
    panel.auto_tracked.remove(&item);
    cancel_pending_automatic(panel, Some(item));
    panel.feedback = None;
    true
}

/// Clear automatic selection and pending claims, retaining manual selection for a new hunt.
pub fn clear_selection(panel: &mut Panel, keep_manual: bool) {
    if keep_manual {
        panel
            .loot_tracked
            .retain(|item| !panel.auto_tracked.contains(item));
    } else {
        panel.loot_tracked.clear();
    }
    panel.auto_tracked.clear();
    cancel_pending_automatic(panel, None);
    panel.feedback = None;
}

fn cancel_pending_automatic(panel: &mut Panel, item: Option<u32>) {
    if panel.pending_drop_groups.is_empty() {
        return;
    }
    Arc::make_mut(&mut panel.pending_drop_groups.0).retain_mut(|receipt| {
        receipt.items.retain(|&(id, qualification)| {
            matches!(qualification, Qualification::Earned)
                || item.is_some_and(|edited| id != edited)
        });
        !receipt.items.is_empty()
    });
    resolve_pending(panel);
}

/// Capture prices and emitted item order once, before catalogue or UI updates can change them.
pub(super) fn receive(
    panel: &mut Panel,
    sequence: u64,
    now: Duration,
    race: Option<NonZeroU32>,
    items: &[oteryn_client_runtime::analyser::AnalyserItemCount],
    tracked_entries: &mut TrackedEntries,
) {
    receive_drop(panel, sequence, now, race, items, tracked_entries, true);
}

pub(super) fn receive_drop(
    panel: &mut Panel,
    sequence: u64,
    now: Duration,
    race: Option<NonZeroU32>,
    items: &[oteryn_client_runtime::analyser::AnalyserItemCount],
    tracked_entries: &mut TrackedEntries,
    personal: bool,
) {
    // Alert once per item type in first-occurrence order. The report still counts every row.
    let mut seen = BTreeSet::new();
    let items: VecDeque<_> = items
        .iter()
        .map(|row| row.item_type.get())
        .filter(|&item| seen.insert(item))
        .map(|item| (item, Qualification::capture(panel, item)))
        .collect();
    if items.is_empty() {
        return;
    }
    let mut receipt = Receipt {
        sequence,
        received_at: now,
        race,
        items,
        personal,
        counted: false,
        alert_epoch: panel.pending_drop_alerts.epoch(),
    };
    if panel.pending_drop_groups.is_empty() && advance(panel, &mut receipt, tracked_entries, now) {
        return;
    }
    let queue = Arc::make_mut(&mut panel.pending_drop_groups.0);
    if queue.len() < MAX_DEFERRED_RECEIPTS {
        queue.push_back(receipt);
        return;
    }
    queue.pop_front();
    queue.push_back(receipt);
    panel.pending_drop_values.0 = panel.pending_drop_values.0.saturating_add(1);

    let mut deferred = std::mem::take(&mut panel.pending_drop_groups);
    drain(panel, Arc::make_mut(&mut deferred.0), tracked_entries, now);
    panel.pending_drop_groups = deferred;
}

/// Consume a contiguous prefix of the head. An incomplete receipt stays in the same queue slot.
fn advance(
    panel: &mut Panel,
    receipt: &mut Receipt,
    tracked_entries: &mut TrackedEntries,
    now: Duration,
) -> bool {
    let expired = now >= receipt.received_at.saturating_add(TRACKED_DROP_LIFETIME);
    while let Some(&(item, qualification)) = receipt.items.front() {
        // A preceding automatic claim can qualify subsequent FIFO entries for that item.
        let earned = if matches!(qualification, Qualification::Earned)
            || panel.auto_tracked.contains(&item)
        {
            true
        } else if panel.loot_tracked.len() >= MAX_TRACKED {
            false
        } else {
            let Some(qualifies) = qualification.qualifies(panel, item) else {
                return false;
            };
            if qualifies {
                panel.loot_tracked.insert(item);
                panel.auto_tracked.insert(item);
            }
            qualifies
        };
        receipt.items.pop_front();
        if earned {
            tracked_entries.insert((receipt.sequence, item));
            if !receipt.personal || expired {
                continue;
            }
            if !receipt.counted {
                panel.tracked_loot_receipts = panel.tracked_loot_receipts.saturating_add(1);
                receipt.counted = true;
            }
            panel.pending_drop_alerts.push(
                receipt.alert_epoch,
                DropAlert {
                    item,
                    race: receipt.race,
                },
            );
        }
    }
    true
}

fn drain(
    panel: &mut Panel,
    queue: &mut VecDeque<Receipt>,
    tracked_entries: &mut TrackedEntries,
    now: Duration,
) {
    while let Some(receipt) = queue.front_mut() {
        if !advance(panel, receipt, tracked_entries, now) {
            break;
        }
        queue.pop_front();
    }
}

pub(super) fn resolve_pending(panel: &mut Panel) {
    if panel.pending_drop_groups.is_empty() {
        return;
    }
    let mut deferred = std::mem::take(&mut panel.pending_drop_groups);
    let mut tracked_entries = TrackedEntries::new();
    let now = panel.clock.elapsed();
    drain(
        panel,
        Arc::make_mut(&mut deferred.0),
        &mut tracked_entries,
        now,
    );
    panel.pending_drop_groups = deferred;
    update_deadlines(panel, &tracked_entries);
}

pub(super) fn update_deadlines(panel: &mut Panel, tracked_entries: &TrackedEntries) {
    if tracked_entries.is_empty() {
        return;
    }
    for history in std::iter::once(&mut panel.loot_drops).chain(
        panel
            .reports
            .values_mut()
            .map(|report| &mut report.loot_drops),
    ) {
        if history
            .iter()
            .any(|drop| tracked_entries.contains(&(drop.receipt, drop.item)))
        {
            for drop in Arc::make_mut(history) {
                if tracked_entries.contains(&(drop.receipt, drop.item)) {
                    drop.expires_at = Some(drop.received_at.saturating_add(TRACKED_DROP_LIFETIME));
                }
            }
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
    tracked: bool,
) {
    let drops = Arc::make_mut(&mut panel.loot_drops);
    if drops.len() == MAX_RECENT {
        drops.pop_front();
        panel.omitted_drops = panel.omitted_drops.saturating_add(1);
    }
    drops.push_back(Drop {
        item,
        race,
        count,
        seconds: now.as_secs(),
        receipt,
        // Observed history predates tracking and remains available for later selection.
        received_at: now,
        expires_at: tracked.then(|| now.saturating_add(TRACKED_DROP_LIFETIME)),
    });
}
/// An item the player follows, as the Drop Tracker lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub item: u32,
    pub name: String,
    pub count: u64,
    /// The gold of one piece; `None` while no price is known.
    pub value: Option<u64>,
    /// The creatures that left it a moment ago and how many they left.
    pub monsters: Vec<(String, u64)>,
}

/// The followed items over the tracker's own interval.
pub fn followed(panel: &Panel, now: Duration) -> Vec<Followed> {
    let report = panel.reports.get(super::Tool::LootTracker.key());
    let (loot, drops) = report.map_or((&panel.loot, &panel.loot_drops), |report| {
        (&report.loot, &report.loot_drops)
    });
    let mut recent: BTreeMap<u32, Vec<&Drop>> = BTreeMap::new();
    for drop in drops.iter() {
        if drop.expires_at.is_some_and(|expiry| now < expiry) {
            recent.entry(drop.item).or_default().push(drop);
        }
    }
    panel
        .loot_tracked
        .iter()
        .map(|item| {
            let mut monsters: Vec<(String, u64)> = Vec::new();
            for drop in recent.get(item).into_iter().flatten() {
                let name = drop.race.map_or_else(
                    || tr!("Creature (race unavailable)").to_owned(),
                    |race| super::view::race_name(panel, race.get()),
                );
                match monsters.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, count)) => *count = count.saturating_add(drop.count),
                    None => monsters.push((name, drop.count)),
                }
            }
            Followed {
                item: *item,
                name: super::view::item_name(panel, *item),
                count: loot.get(item).map_or(0, |row| row.count),
                value: panel
                    .item_info
                    .get(item)
                    .map(|info| info.coin_worth)
                    .filter(|worth| *worth != 0)
                    .or_else(|| panel.loot_unit_value(*item)),
                monsters,
            }
        })
        .collect()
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
    let _ = analyser_writeln!(
        text,
        "Auto-track at unit value: {} (0 disables)",
        "Śledź automatycznie od ceny: {} (0 wyłącza)",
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
            analyser_local!("tracked", "śledzony")
        } else {
            analyser_local!("observed", "zaobserwowany")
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
    if panel.pending_drop_values.count() != 0 {
        let _ = lwrite!(
            text,
            "Deferred loot receipts omitted: {}\r\n",
            panel.pending_drop_values.count()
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
