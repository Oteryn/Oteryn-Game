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
