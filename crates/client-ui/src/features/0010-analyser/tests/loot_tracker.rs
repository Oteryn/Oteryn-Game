use std::time::Duration;

use super::{
    Panel, Tool, panel_text,
    protocol::{AnalyserFact, apply_at, recover, reset},
};

#[test]
fn loot_tracker_filters_confirmed_drop_history_and_preserves_selection_on_reset()
-> Result<(), &'static str> {
    use oteryn_client_runtime::analyser::AnalyserItemCount;
    let item = |id, count| -> Result<AnalyserItemCount, &'static str> {
        Ok(AnalyserItemCount {
            item_type: std::num::NonZeroU32::new(id).ok_or("item")?,
            count: std::num::NonZeroU16::new(count).ok_or("count")?,
        })
    };
    let mut panel = Panel {
        selected: true,
        tool: Tool::LootTracker,
        ..Default::default()
    };
    apply_at(
        &mut panel,
        &[AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![item(6, 3)?, item(7, 1)?],
            gold: 0,
        }],
        2,
    );
    apply_at(
        &mut panel,
        &[AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![item(6, 2)?],
            gold: 0,
        }],
        65,
    );
    assert!(!panel.open);
    assert!(!super::tracking::select(&mut panel, "0", true));
    assert!(!super::tracking::select(&mut panel, "999", true));
    assert!(super::tracking::select(&mut panel, "6", true));
    panel.loot_only_tracked = true;
    let text = super::tracking::text(&panel, Duration::from_secs(65));
    assert!(text.contains("#6 Name unresolved (tracked) · 5 confirmed items"));
    assert!(text.contains("+65s · #6 × 2"));
    assert!(text.contains("+2s · #6 × 3"));
    assert!(!text.contains("#7"));
    assert_eq!(
        panel.loot.get(&6).ok_or("loot row")?.history.values(65),
        vec![3, 2]
    );
    reset(&mut panel);
    assert!(panel.loot_tracked.contains(&6) && panel.loot_only_tracked);
    assert!(panel.loot_drops.is_empty());
    assert!(panel_text(&panel).contains("no confirmed drops"));
    assert!(super::tracking::select(&mut panel, "6", false));
    assert!(!panel_text(&panel).contains("#6"));
    recover(&mut panel);
    assert!(panel.loot_tracked.is_empty());
    Ok(())
}

#[test]
fn loot_tracker_bounds_recent_entries_without_losing_item_totals() {
    let mut panel = Panel {
        selected: true,
        tool: Tool::LootTracker,
        ..Default::default()
    };
    let fact = AnalyserFact::KillLoot {
        race: None,
        corpse_items: vec![oteryn_client_runtime::analyser::AnalyserItemCount {
            item_type: std::num::NonZeroU32::MIN,
            count: std::num::NonZeroU16::MIN,
        }],
        gold: 0,
    };
    for seconds in 0..=super::tracking::MAX_RECENT as u64 {
        apply_at(&mut panel, std::slice::from_ref(&fact), seconds);
    }
    assert_eq!(panel.loot_drops.len(), super::tracking::MAX_RECENT);
    assert_eq!(panel.omitted_drops, 1);
    assert_eq!(panel.loot_items, super::tracking::MAX_RECENT as u64 + 1);
    assert!(panel_text(&panel).contains("Earlier recent entries omitted: 1"));
}

#[test]
fn loot_tracker_confirmed_tracked_entry_expires_at_sixty_seconds() {
    use std::num::{NonZeroU16, NonZeroU32};

    let item = NonZeroU32::MIN;
    let mut panel = Panel {
        selected: true,
        tool: Tool::LootTracker,
        loot_only_tracked: true,
        loot_tracked: [item.get()].into(),
        drop_race_names: [(1, "Cave rat".into())].into(),
        ..Default::default()
    };
    apply_at(
        &mut panel,
        &[AnalyserFact::KillLoot {
            race: Some(NonZeroU32::MIN),
            corpse_items: vec![oteryn_client_runtime::analyser::AnalyserItemCount {
                item_type: item,
                count: NonZeroU16::MIN,
            }],
            gold: 0,
        }],
        10,
    );
    let entry = "+10s · #1 × 1 · Cave rat";
    assert!(super::tracking::text(&panel, Duration::from_millis(69_999)).contains(entry));
    let expired = super::tracking::text(&panel, Duration::from_secs(70));
    assert!(!expired.contains(entry));
    assert!(expired.contains("1 confirmed items"));
}

#[test]
fn late_auto_track_reply_preserves_the_drop_and_its_original_deadline()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let item = NonZeroU32::MIN;
    let mut panel = Panel {
        selected: true,
        tool: Tool::LootTracker,
        loot_only_tracked: true,
        drop_race_names: [(1, "Cave rat".into())].into(),
        ..Default::default()
    };
    super::protocol::reset_tool(&mut panel);
    let fact = AnalyserFact::KillLoot {
        race: Some(NonZeroU32::MIN),
        corpse_items: vec![AnalyserItemCount {
            item_type: item,
            count: NonZeroU16::MIN,
        }],
        gold: 0,
    };
    apply_at(&mut panel, std::slice::from_ref(&fact), 1);
    panel.auto_track_value = 100;
    apply_at(&mut panel, &[fact], 10);
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert!(panel.pending_drop_alerts.is_empty());

    assert!(super::protocol::catalogue_request(&mut panel).is_some());
    let reply = GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&[ItemInfo {
            item_type: item.get(),
            name: "Crystal coin".into(),
            coin_worth: 100,
        }])?,
    };
    assert!(super::protocol::catalogue_result(&mut panel, &reply));
    assert_eq!(panel.tracked_loot_receipts, 1);
    let alerts = panel
        .pending_drop_alerts
        .iter()
        .map(|alert| (alert.item, alert.race))
        .collect::<Vec<_>>();
    let recent = "+10s · #1 × 1 · Cave rat";
    let historical = "+1s · #1 × 1 · Cave rat";
    assert_eq!(panel.reports[Tool::LootTracker.key()].loot_drops.len(), 2);
    let assert_projection = |projection: &Panel| {
        let before = super::tracking::text(projection, Duration::from_millis(69_999));
        let at_deadline = super::tracking::text(projection, Duration::from_secs(70));
        assert_eq!(
            (
                alerts.as_slice(),
                before.contains(recent),
                at_deadline.contains(recent),
                at_deadline.contains(historical)
            ),
            (
                [(item.get(), Some(NonZeroU32::MIN))].as_slice(),
                true,
                false,
                true
            )
        );
    };
    assert_projection(&panel);
    let mut report = panel
        .reports
        .remove(Tool::LootTracker.key())
        .ok_or("tracker report")?;
    report.swap(&mut panel);
    assert_projection(&panel);
    assert!(!super::protocol::catalogue_result(&mut panel, &reply));
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(panel.pending_drop_alerts.len(), 1);
    Ok(())
}

fn assert_auto_track_catalogue_parity(
    receipts: &[(u64, u64, u32)],
    tracked_races: &[u32],
) -> Result<Panel, Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let item = NonZeroU32::MIN;
    let info = ItemInfo {
        item_type: item.get(),
        name: "Crystal coin".into(),
        coin_worth: 100,
    };
    let mut cached = Panel {
        selected: true,
        tool: Tool::LootTracker,
        ..Default::default()
    };
    super::protocol::reset_tool(&mut cached);
    let mut delayed = cached.clone();
    cached.item_info.insert(item.get(), info.clone());

    for &(threshold, seconds, race) in receipts {
        let fact = AnalyserFact::KillLoot {
            race: NonZeroU32::new(race),
            corpse_items: vec![AnalyserItemCount {
                item_type: item,
                count: NonZeroU16::MIN,
            }],
            gold: 0,
        };
        for panel in [&mut cached, &mut delayed] {
            panel.auto_track_value = threshold;
            apply_at(panel, std::slice::from_ref(&fact), seconds);
        }
    }

    assert_eq!(delayed.tracked_loot_receipts, 0);
    assert!(delayed.pending_drop_alerts.is_empty());
    assert!(super::protocol::catalogue_request(&mut delayed).is_some());
    assert!(super::protocol::catalogue_result(
        &mut delayed,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&[info])?,
        },
    ));

    let expected_alerts: Vec<_> = tracked_races
        .iter()
        .map(|&race| (item.get(), NonZeroU32::new(race)))
        .collect();
    for panel in [&cached, &delayed] {
        let alerts: Vec<_> = panel
            .pending_drop_alerts
            .iter()
            .map(|alert| (alert.item, alert.race))
            .collect();
        assert_eq!(alerts, expected_alerts);
        assert_eq!(panel.tracked_loot_receipts, tracked_races.len() as u64);
    }
    assert_eq!(delayed.loot_drops, cached.loot_drops);
    assert_eq!(
        delayed.reports[Tool::LootTracker.key()].loot_drops,
        cached.reports[Tool::LootTracker.key()].loot_drops,
    );
    Ok(cached)
}

#[test]
fn auto_track_threshold_changes_match_cached_and_delayed_catalogue()
-> Result<(), Box<dyn std::error::Error>> {
    let cached = assert_auto_track_catalogue_parity(&[(200, 1, 1), (0, 5, 2), (50, 10, 3)], &[3])?;
    let before = super::tracking::text(&cached, Duration::from_millis(69_999));
    let expired = super::tracking::text(&cached, Duration::from_secs(70));
    assert!(before.contains("+10s · #1 × 1"));
    assert!(!expired.contains("+10s · #1 × 1"));
    assert!(expired.contains("+1s · #1 × 1"));
    assert!(expired.contains("+5s · #1 × 1"));
    Ok(())
}

#[test]
fn auto_track_catalogue_parity_when_threshold_is_disabled() -> Result<(), Box<dyn std::error::Error>>
{
    assert_auto_track_catalogue_parity(&[(50, 1, 1), (0, 5, 2)], &[1, 2])?;
    Ok(())
}

#[test]
fn auto_track_catalogue_parity_when_threshold_is_raised() -> Result<(), Box<dyn std::error::Error>>
{
    assert_auto_track_catalogue_parity(&[(50, 1, 1), (200, 5, 2)], &[1, 2])?;
    Ok(())
}

#[test]
fn auto_track_catalogue_replays_platinum_receipt_after_queue_capacity()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let gold = NonZeroU32::new(3031).ok_or("gold coin")?;
    let platinum = NonZeroU32::new(3035).ok_or("platinum coin")?;
    let platinum_race = NonZeroU32::new(2);
    let drop = |item_type, race, gold| AnalyserFact::KillLoot {
        race,
        corpse_items: vec![AnalyserItemCount {
            item_type,
            count: NonZeroU16::MIN,
        }],
        gold,
    };
    let platinum_drop = drop(platinum, platinum_race, 100);
    let gold_drop = drop(gold, Some(NonZeroU32::MIN), 1);
    let mut panel = Panel {
        selected: true,
        auto_track_value: 50,
        ..Default::default()
    };

    // The analyser receives the confirmed facts even with ordinary loot messages disabled.
    apply_at(&mut panel, &[platinum_drop], 1);
    apply_at(&mut panel, std::slice::from_ref(&gold_drop), 2);
    panel.auto_track_value = 0;
    for seconds in 3..=1025 {
        apply_at(&mut panel, std::slice::from_ref(&gold_drop), seconds);
    }
    assert_eq!(panel.loot_receipt_sequence, 1025);
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert!(panel.pending_drop_alerts.is_empty());

    let query = super::protocol::catalogue_request(&mut panel).ok_or("catalogue request")?;
    assert_eq!(
        decode_request(&query.payload)?,
        [gold.get(), platinum.get()]
    );
    let reply = GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&[
            ItemInfo {
                item_type: gold.get(),
                name: "Gold coin".into(),
                coin_worth: 1,
            },
            ItemInfo {
                item_type: platinum.get(),
                name: "Platinum coin".into(),
                coin_worth: 100,
            },
        ])?,
    };
    assert!(super::protocol::catalogue_result(&mut panel, &reply));
    assert_eq!(panel.loot_tracked, [platinum.get()].into());
    let alerts = || {
        panel
            .pending_drop_alerts
            .iter()
            .map(|alert| (alert.item, alert.race))
            .collect::<Vec<_>>()
    };
    assert_eq!(alerts(), [(platinum.get(), platinum_race)]);
    assert_eq!(panel.tracked_loot_receipts, 1);

    assert!(!super::protocol::catalogue_result(&mut panel, &reply));
    assert_eq!(panel.pending_drop_alerts.len(), 1);
    assert_eq!(panel.tracked_loot_receipts, 1);
    Ok(())
}

#[test]
fn auto_track_catalogue_counts_overflow_corpse_once_across_pages()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, MAX_ITEMS, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let platinum = MAX_ITEMS as u32;
    let crystal = platinum + 1;
    let race = Some(NonZeroU32::MIN);
    let corpse_items = (1..=crystal)
        .map(|id| {
            Ok(AnalyserItemCount {
                item_type: NonZeroU32::new(id).ok_or("item type")?,
                count: NonZeroU16::MIN,
            })
        })
        .collect::<Result<_, &'static str>>()?;
    let mut panel = Panel {
        selected: true,
        auto_track_value: 50,
        ..Default::default()
    };
    apply_at(
        &mut panel,
        &[AnalyserFact::KillLoot {
            race,
            corpse_items,
            gold: 10_100,
        }],
        0,
    );
    panel.auto_track_value = 0;
    let gold_drop = AnalyserFact::KillLoot {
        race: None,
        corpse_items: vec![AnalyserItemCount {
            item_type: NonZeroU32::MIN,
            count: NonZeroU16::MIN,
        }],
        gold: 1,
    };
    for seconds in 1..=super::tracking::MAX_RECENT as u64 {
        apply_at(&mut panel, std::slice::from_ref(&gold_drop), seconds);
    }

    let page = |panel: &mut Panel, command_id, expected_ids: &[u32]| {
        let query = super::protocol::catalogue_request(panel).ok_or("catalogue request")?;
        let ids = decode_request(&query.payload)?;
        assert_eq!(ids, expected_ids);
        let rows: Vec<_> = ids
            .into_iter()
            .map(|item_type| {
                let (name, coin_worth) = if item_type == crystal {
                    ("Crystal coin", 10_000)
                } else if item_type == platinum {
                    ("Platinum coin", 100)
                } else {
                    ("Gold coin", 1)
                };
                ItemInfo {
                    item_type,
                    name: name.into(),
                    coin_worth,
                }
            })
            .collect();
        assert!(super::protocol::catalogue_result(
            panel,
            &GatedCommandResult {
                command_id,
                server_sequence: command_id,
                status: CommandStatus::Accepted,
                payload: encode_reply(&rows)?,
            }
        ));
        Ok::<_, &'static str>(())
    };
    let first_page: Vec<_> = (1..=platinum).collect();
    page(&mut panel, 1, &first_page)?;
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(panel.pending_drop_alerts.len(), 1);
    page(&mut panel, 2, &[crystal])?;
    assert_eq!(panel.tracked_loot_receipts, 1);
    let alerts: Vec<_> = panel
        .pending_drop_alerts
        .iter()
        .map(|alert| (alert.item, alert.race))
        .collect();
    assert_eq!(alerts, [(platinum, race), (crystal, race)]);
    Ok(())
}

#[test]
fn auto_track_catalogue_keeps_incoming_platinum_at_capacity()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let gold = NonZeroU32::new(3031).ok_or("gold coin")?;
    let platinum = NonZeroU32::new(3035).ok_or("platinum coin")?;
    let platinum_race = NonZeroU32::new(2);
    let drop = |item_type, race, gold| AnalyserFact::KillLoot {
        race,
        corpse_items: vec![AnalyserItemCount {
            item_type,
            count: NonZeroU16::MIN,
        }],
        gold,
    };
    let mut panel = Panel {
        selected: true,
        auto_track_value: 50,
        ..Default::default()
    };
    let gold_drop = drop(gold, None, 1);
    let capacity = super::tracking::MAX_RECENT as u64;
    for seconds in 0..capacity {
        apply_at(&mut panel, std::slice::from_ref(&gold_drop), seconds);
    }
    apply_at(&mut panel, &[drop(platinum, platinum_race, 100)], capacity);
    assert_eq!(panel.loot_receipt_sequence, capacity + 1);
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert!(panel.pending_drop_alerts.is_empty());

    let query = super::protocol::catalogue_request(&mut panel).ok_or("catalogue request")?;
    assert_eq!(
        decode_request(&query.payload)?,
        [gold.get(), platinum.get()]
    );
    let reply = GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&[
            ItemInfo {
                item_type: gold.get(),
                name: "Gold coin".into(),
                coin_worth: 1,
            },
            ItemInfo {
                item_type: platinum.get(),
                name: "Platinum coin".into(),
                coin_worth: 100,
            },
        ])?,
    };
    assert!(super::protocol::catalogue_result(&mut panel, &reply));
    assert_eq!(panel.loot_tracked, [platinum.get()].into());
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(panel.pending_drop_alerts.len(), 1);
    let alert = panel.pending_drop_alerts.front().ok_or("platinum alert")?;
    assert_eq!((alert.item, alert.race), (platinum.get(), platinum_race));
    Ok(())
}

#[test]
fn auto_track_nonconsecutive_receipts_keep_their_arrival_order()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let drop = |item, race| AnalyserFact::KillLoot {
        race: NonZeroU32::new(race),
        corpse_items: vec![AnalyserItemCount {
            item_type: item,
            count: NonZeroU16::MIN,
        }],
        gold: 0,
    };
    let platinum = NonZeroU32::new(2).ok_or("platinum")?;
    for (seconds, (threshold, race)) in [(101, 1), (100, 2), (101, 1)].into_iter().enumerate() {
        panel.auto_track_value = threshold;
        apply_at(&mut panel, &[drop(platinum, race)], seconds as u64);
    }
    for seconds in 3..=1028 {
        apply_at(&mut panel, &[drop(NonZeroU32::MIN, 3)], seconds);
    }
    let query = super::protocol::catalogue_request(&mut panel).ok_or("query")?;
    let rows: Vec<_> = decode_request(&query.payload)?
        .into_iter()
        .map(|item_type| ItemInfo {
            item_type,
            name: format!("Coin {item_type}"),
            coin_worth: if item_type == platinum.get() { 100 } else { 1 },
        })
        .collect();
    assert!(super::protocol::catalogue_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&rows)?,
        }
    ));
    assert_eq!(panel.tracked_loot_receipts, 2);
    assert_eq!(
        panel
            .pending_drop_alerts
            .iter()
            .filter_map(|alert| alert.race.map(NonZeroU32::get))
            .collect::<Vec<_>>(),
        [2, 1]
    );
    Ok(())
}

#[test]
fn deferred_fifo_retains_and_resolves_all_2047_gold_receipts()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let item_type = NonZeroU32::new(3031).ok_or("gold coin")?;
    let drop = AnalyserFact::KillLoot {
        race: Some(NonZeroU32::MIN),
        corpse_items: vec![AnalyserItemCount {
            item_type,
            count: NonZeroU16::MIN,
        }],
        gold: 1,
    };
    let mut panel = Panel {
        selected: true,
        auto_track_value: 1,
        ..Default::default()
    };
    let total = super::tracking::MAX_RECENT as u64 + 1023;
    for seconds in 0..total {
        apply_at(&mut panel, std::slice::from_ref(&drop), seconds);
    }
    assert_eq!(panel.loot_drops.len(), super::tracking::MAX_RECENT);
    assert_eq!(panel.omitted_drops, 1023);
    assert_eq!(panel.pending_drop_groups.len(), total as usize);
    assert_eq!(panel.pending_drop_values.count(), 0);
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert!(super::protocol::catalogue_request(&mut panel).is_some());
    assert!(super::protocol::catalogue_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                item_type: item_type.get(),
                name: "Gold coin".into(),
                coin_worth: 1,
            }])?,
        }
    ));
    assert_eq!(panel.tracked_loot_receipts, total);
    assert!(panel.pending_drop_groups.is_empty());
    Ok(())
}

#[test]
fn a_full_identity_cache_can_still_resolve_the_fifo_head() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let capacity = super::state::items::MAX_ITEM_DETAILS;
    let cached = |item_type| ItemInfo {
        item_type,
        name: format!("Item {item_type}"),
        coin_worth: 100,
    };
    let mut panel = Panel {
        selected: true,
        auto_track_value: 100,
        item_info: (2..).take(capacity).map(|id| (id, cached(id))).collect(),
        ..Default::default()
    };
    let drop = |item_type, rows| AnalyserFact::KillLoot {
        race: None,
        corpse_items: vec![
            AnalyserItemCount {
                item_type,
                count: NonZeroU16::MIN,
            };
            rows
        ],
        gold: 0,
    };
    apply_at(
        &mut panel,
        &[
            drop(NonZeroU32::MIN, 2),
            drop(NonZeroU32::new(2).ok_or("cached item")?, 1),
        ],
        1,
    );
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert_eq!(
        super::protocol::catalogue_progress(&panel),
        Some((capacity, 1))
    );
    let query = super::protocol::catalogue_request(&mut panel).ok_or("FIFO head query")?;
    assert_eq!(decode_request(&query.payload)?, [1]);
    assert!(super::protocol::catalogue_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                coin_worth: 1,
                ..cached(1)
            }])?,
        }
    ));
    assert_eq!(panel.item_info.len(), capacity);
    assert!(panel.pending_drop_groups.is_empty());
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(panel.loot_tracked, [2].into());
    Ok(())
}

fn assert_deferred_loot_replay(
    receipts: impl IntoIterator<Item = (u64, u32, &'static [u32])>,
    tracked_slots: usize,
    expected_count: u64,
    expected_alerts: &[(u32, u32)],
) -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let info = |item_type| ItemInfo {
        item_type,
        name: format!("Coin {item_type}"),
        coin_worth: match item_type {
            3031 => 1,
            3035 => 100,
            3043 => 10_000,
            _ => 0,
        },
    };
    let mut delayed = Panel {
        selected: true,
        loot_tracked: (1..=tracked_slots as u32).collect(),
        ..Default::default()
    };
    let mut cached = delayed.clone();
    cached
        .item_info
        .extend([3031, 3035, 3043].into_iter().map(|id| (id, info(id))));

    let filler = std::iter::repeat_n((50, 1, &[3031][..]), super::tracking::MAX_RECENT);
    for (second, (threshold, race, items)) in receipts.into_iter().chain(filler).enumerate() {
        let corpse_items = items
            .iter()
            .map(|&id| {
                Ok(AnalyserItemCount {
                    item_type: NonZeroU32::new(id).ok_or("item type")?,
                    count: NonZeroU16::MIN,
                })
            })
            .collect::<Result<_, &str>>()?;
        let fact = AnalyserFact::KillLoot {
            race: NonZeroU32::new(race),
            corpse_items,
            gold: items.iter().map(|&id| info(id).coin_worth).sum(),
        };
        for panel in [&mut cached, &mut delayed] {
            panel.auto_track_value = threshold;
            apply_at(panel, std::slice::from_ref(&fact), second as u64);
        }
    }

    let query = super::protocol::catalogue_request(&mut delayed).ok_or("catalogue request")?;
    let rows = decode_request(&query.payload)?
        .into_iter()
        .map(info)
        .collect::<Vec<_>>();
    assert!(super::protocol::catalogue_result(
        &mut delayed,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&rows)?,
        }
    ));

    let outcome = |panel: &Panel| {
        (
            panel.tracked_loot_receipts,
            panel
                .pending_drop_alerts
                .iter()
                .map(|alert| (alert.item, alert.race.map_or(0, NonZeroU32::get)))
                .collect::<Vec<_>>(),
        )
    };
    let expected = outcome(&cached);
    assert_eq!(expected, (expected_count, expected_alerts.to_vec()));
    assert_eq!(outcome(&delayed), expected);
    assert_eq!(delayed.loot_tracked, cached.loot_tracked);
    Ok(())
}

#[test]
fn deferred_loot_replays_interleaved_thresholds() -> Result<(), Box<dyn std::error::Error>> {
    let platinum = &[3035][..];
    assert_deferred_loot_replay(
        [(200, 1, platinum), (50, 1, platinum), (200, 1, platinum)],
        0,
        2,
        &[(3035, 1), (3035, 1)],
    )
}

#[test]
fn deferred_loot_replays_interleaved_races() -> Result<(), Box<dyn std::error::Error>> {
    let platinum = &[3035][..];
    assert_deferred_loot_replay(
        [(50, 1, platinum), (50, 2, platinum), (50, 1, platinum)],
        0,
        3,
        &[(3035, 1), (3035, 2), (3035, 1)],
    )
}

#[test]
fn deferred_loot_keeps_duplicate_items_in_a_receipt() -> Result<(), Box<dyn std::error::Error>> {
    assert_deferred_loot_replay([(50, 1, &[3035, 3035][..])], 0, 1, &[(3035, 1), (3035, 1)])
}

#[test]
fn deferred_loot_assigns_last_tracker_slot_in_item_order() -> Result<(), Box<dyn std::error::Error>>
{
    assert_deferred_loot_replay(
        [(50, 1, &[3043, 3035][..])],
        super::tracking::MAX_TRACKED - 1,
        1,
        &[(3043, 1)],
    )
}

#[test]
fn deferred_loot_keeps_qualifying_receipt_past_aggregate_cap()
-> Result<(), Box<dyn std::error::Error>> {
    let gold = (1..=16_384).map(|race| (50, race, &[3031][..]));
    let receipts = gold.chain([(50, 1, &[3035][..])]);
    assert_deferred_loot_replay(receipts, 0, 1, &[(3035, 1)])
}

#[test]
fn deferred_loot_awards_the_last_tracker_slot_in_receipt_order_across_pages()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, MAX_ITEMS, decode_request, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let crystal = 3043;
    let platinum = 3035;
    let info = |item_type| ItemInfo {
        item_type,
        name: format!("Item {item_type}"),
        coin_worth: match item_type {
            3043 => 10_000,
            3035 => 100,
            _ => 0,
        },
    };
    let mut delayed = Panel {
        selected: true,
        open: true,
        auto_track_value: 50,
        loot_tracked: (1..super::tracking::MAX_TRACKED as u32).collect(),
        ..Default::default()
    };
    // Start a page containing platinum before either drop has arrived.
    let fillers = (super::tracking::MAX_TRACKED as u32..).take(MAX_ITEMS - 1);
    for id in fillers.chain([platinum]) {
        apply_at(
            &mut delayed,
            &[AnalyserFact::SupplyUsed(AnalyserItemCount {
                item_type: NonZeroU32::new(id).ok_or("supply item type")?,
                count: NonZeroU16::MIN,
            })],
            0,
        );
    }
    let first = super::protocol::catalogue_request(&mut delayed).ok_or("first catalogue page")?;
    let mut cached = delayed.clone();
    cached.catalogue_pending.clear();

    for (second, id) in [(1, crystal), (2, platinum)] {
        cached.item_info.insert(id, info(id));
        let fact = AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![AnalyserItemCount {
                item_type: NonZeroU32::new(id).ok_or("loot item type")?,
                count: NonZeroU16::MIN,
            }],
            gold: info(id).coin_worth,
        };
        for panel in [&mut cached, &mut delayed] {
            apply_at(panel, std::slice::from_ref(&fact), second);
        }
    }

    let reply = |panel: &mut Panel,
                 payload: &[u8],
                 server_sequence|
     -> Result<(), Box<dyn std::error::Error>> {
        let rows: Vec<_> = decode_request(payload)?.into_iter().map(info).collect();
        assert!(super::protocol::catalogue_result(
            panel,
            &GatedCommandResult {
                command_id: 1,
                server_sequence,
                status: CommandStatus::Accepted,
                payload: encode_reply(&rows)?,
            }
        ));
        Ok(())
    };
    reply(&mut delayed, &first.payload, 2)?;
    assert!(delayed.item_info.contains_key(&platinum));
    assert_eq!(delayed.tracked_loot_receipts, 0);

    let second = super::protocol::catalogue_request(&mut delayed).ok_or("second catalogue page")?;
    reply(&mut delayed, &second.payload, 3)?;
    assert!(cached.loot_tracked.contains(&crystal));
    assert_eq!(delayed.loot_tracked, cached.loot_tracked);
    assert_eq!(delayed.tracked_loot_receipts, 1);
    let alerts: Vec<_> = delayed
        .pending_drop_alerts
        .iter()
        .map(|alert| alert.item)
        .collect();
    assert_eq!(alerts, [crystal]);
    Ok(())
}

#[test]
fn deferred_loot_bounds_repeated_unidentified_receipts_while_closed()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, encode_reply},
        raw_feature::GatedCommandResult,
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let item_type = NonZeroU32::new(3031).ok_or("gold coin")?;
    let fact = AnalyserFact::KillLoot {
        race: None,
        corpse_items: vec![AnalyserItemCount {
            item_type,
            count: NonZeroU16::MIN,
        }],
        gold: 1,
    };
    let mut panel = Panel {
        selected: true,
        auto_track_value: 1,
        ..Default::default()
    };
    let cap = super::tracking::MAX_DEFERRED_RECEIPTS;
    for second in 0..=cap {
        apply_at(&mut panel, std::slice::from_ref(&fact), second as u64);
    }
    assert!(!panel.open);
    assert_eq!(panel.loot_items, cap as u64 + 1);
    assert_eq!(panel.pending_drop_groups.len(), cap);
    assert_eq!(panel.pending_drop_values.count(), 1);
    assert_eq!(panel.tracked_loot_receipts, 0);

    assert!(super::protocol::catalogue_request(&mut panel).is_some());
    assert!(super::protocol::catalogue_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&[ItemInfo {
                item_type: item_type.get(),
                name: "Gold coin".into(),
                coin_worth: 1,
            }])?,
        }
    ));
    assert_eq!(panel.tracked_loot_receipts, cap as u64);
    Ok(())
}
