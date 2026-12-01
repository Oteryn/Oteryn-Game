use super::{
    Panel,
    protocol::{AnalyserFact, apply_at},
};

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
