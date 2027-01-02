use super::{Panel, Tool, panel_text, protocol::*, select_tool};
#[test]
fn confirmed_state_is_visible() -> Result<(), &'static str> {
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    apply(
        &mut panel,
        &[
            AnalyserFact::Kill { race: None },
            AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![],
                gold: 7,
            },
            AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![],
                gold: 3,
            },
            AnalyserFact::Experience { raw: 8, gained: 0 },
            AnalyserFact::Dropped(std::num::NonZeroU32::new(2).ok_or("count")?),
        ],
    );
    assert_eq!(
        (
            panel.kills,
            panel.gold,
            panel.raw_xp,
            panel.gained_xp,
            panel.dropped
        ),
        (1, 10, 8, 0, 2)
    );
    assert!(panel_text(&panel).contains("Kills: 1"));
    reset(&mut panel);
    assert!(panel.selected);
    assert_eq!(panel.gold, 0);
    panel.selected = false;
    apply(&mut panel, &[AnalyserFact::Kill { race: None }]);
    assert_eq!(panel.kills, 0);
    Ok(())
}

#[test]
fn selector_keeps_confirmed_totals_and_shows_only_the_selected_tool() {
    use super::Tool;
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    apply(
        &mut panel,
        &[
            AnalyserFact::Kill { race: None },
            AnalyserFact::Experience {
                raw: 25,
                gained: 30,
            },
        ],
    );
    panel.tool = Tool::Experience;
    let text = panel_text(&panel);
    assert!(text.contains("Experience: 25 raw / 30 gained"));
    assert!(!text.contains("Kills:"));
    panel.tool = Tool::Hunting;
    assert!(panel_text(&panel).contains("Kills: 1"));
    assert!(!panel_text(&panel).contains("Experience:"));
    reset(&mut panel);
    assert_eq!(panel.tool, Tool::Hunting);
    assert!(panel_text(&panel).contains("Kills: 0"));
    for tool in Tool::ALL {
        panel.tool = tool;
        assert!(panel_text(&panel).contains(tool.title()));
    }
}

#[test]
fn analytics_selector_opens_independent_tools_over_confirmed_totals() {
    let mut panel = Panel {
        selected: true,
        kills: 2,
        gained_xp: 30,
        ..Default::default()
    };
    assert!(select_tool(&mut panel, "xp"));
    assert!(panel_text(&panel).starts_with("XP Analyser"));
    assert!(!panel_text(&panel).contains("Kills:"));
    assert!(select_tool(&mut panel, "kills"));
    assert!(panel_text(&panel).contains("Kills: 2"));
    assert_eq!(panel.gained_xp, 30);
    assert!(!select_tool(&mut panel, "unknown"));
    assert_eq!(panel.tool, Tool::Kills);
}

#[test]
fn every_analyser_tool_marks_a_dropped_server_feed_incomplete() {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    apply(
        &mut panel,
        &[AnalyserFact::Dropped(std::num::NonZeroU32::MIN)],
    );
    for tool in Tool::ALL {
        panel.tool = tool;
        assert!(
            panel_text(&panel).contains("Session feed incomplete: 1 fact(s) dropped"),
            "{}",
            tool.key()
        );
    }
}

#[test]
fn analyser_recovery_discards_generation_scoped_item_details_and_keeps_the_prices() {
    let mut panel = Panel {
        selected: true,
        open: true,
        tool: Tool::Supply,
        ..Default::default()
    };
    assert!(super::set_item_price(&mut panel, "6", "7"));
    assert!(super::set_xp_goal(&mut panel, "100"));
    panel.item_info.insert(
        6,
        oteryn_client_runtime::analyser::ItemInfo {
            item_type: 6,
            name: "Old generation".into(),
            coin_worth: 0,
        },
    );
    panel.catalogue_pending.push(6);
    recover(&mut panel);
    assert!(panel.item_info.is_empty());
    // The shell saves the prices as the player's choice: dropping them would be saved as an edit.
    assert_eq!(panel.supply_prices.get(&6), Some(&7));
    assert_eq!(panel.supply_cost(), 0);
    assert!(panel.catalogue_pending.is_empty());
    assert!(panel.goal_xp.is_none());
    assert_eq!(
        (panel.selected, panel.open, panel.tool),
        (true, true, Tool::Supply)
    );
}

#[test]
fn hunting_session_reports_signed_balance_rates_and_credited_kills() -> Result<(), &'static str> {
    use oteryn_client_runtime::analyser::{AnalyserItemCount, ItemInfo};
    let mut panel = Panel {
        selected: true,
        tool: Tool::Session,
        ..Default::default()
    };
    panel.item_info.insert(
        6,
        ItemInfo {
            item_type: 6,
            name: "Bandage".into(),
            coin_worth: 0,
        },
    );
    panel.supply_prices.insert(6, 7);
    apply_at(
        &mut panel,
        &[
            AnalyserFact::Kill {
                race: std::num::NonZeroU32::new(7),
            },
            AnalyserFact::Kill { race: None },
            AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![],
                gold: 10,
            },
            AnalyserFact::Experience {
                raw: 50,
                gained: 60,
            },
            AnalyserFact::SupplyUsed(AnalyserItemCount {
                item_type: std::num::NonZeroU32::new(6).ok_or("item")?,
                count: std::num::NonZeroU16::new(3).ok_or("count")?,
            }),
            AnalyserFact::Dropped(std::num::NonZeroU32::MIN),
        ],
        0,
    );
    let text = super::view::session_text_at(&panel, 60);
    for expected in [
        "Elapsed: 60 seconds",
        "XP/h: 3600",
        "Priced balance: -11 gold",
        "Priced balance/h: -660 gold",
        "Kills: 2",
        "Race #7: 1",
        "Race unavailable: 1",
        "Bandage",
        "Dropped facts: 1",
        "resolved, priced items",
    ] {
        assert!(text.contains(expected), "missing {expected}: {text}");
    }
    assert!(!super::view::session_text_at(&panel, 0).contains("NaN"));
    reset(&mut panel);
    assert!(panel.kills_by_race.is_empty());
    assert_eq!(panel.supply_cost(), 0);
    Ok(())
}

#[test]
fn party_split_conserves_positive_negative_and_remainder_balances() -> Result<(), &'static str> {
    use oteryn_client_runtime::analyser::party::Member;
    for values in [
        vec![(100, 10), (0, 20), (5, 0)],
        vec![(0, 100), (0, 11), (0, 0)],
        vec![(0, 0), (0, 0), (1, 0)],
    ] {
        let mut rows: Vec<_> = values
            .iter()
            .enumerate()
            .map(|(i, (loot, cost))| Member {
                handle: i as u64 + 1,
                name: format!("Scout {i}"),
                available: true,
                loot_value: *loot,
                supply_cost: *cost,
                ..Default::default()
            })
            .collect();
        let mut balances: std::collections::BTreeMap<_, _> = rows
            .iter()
            .map(|r| {
                (
                    r.handle,
                    i128::from(r.loot_value) - i128::from(r.supply_cost),
                )
            })
            .collect();
        let original: i128 = balances.values().sum();
        let transfers = super::party::split(&rows).ok_or("complete report")?;
        for transfer in &transfers {
            *balances.get_mut(&transfer.from).ok_or("payer")? -=
                i128::try_from(transfer.gold).map_err(|_| "transfer overflow")?;
            *balances.get_mut(&transfer.to).ok_or("receiver")? +=
                i128::try_from(transfer.gold).map_err(|_| "transfer overflow")?;
        }
        assert_eq!(balances.values().sum::<i128>(), original);
        assert!(balances.values().max().ok_or("max")? - balances.values().min().ok_or("min")? <= 1);
        rows.reverse();
        assert_eq!(super::party::split(&rows), Some(transfers));
        rows[0].unpriced_supplies = 1;
        assert!(super::party::split(&rows).is_none());
        rows[0].unpriced_supplies = 0;
        rows[0].available = false;
        assert!(super::party::split(&rows).is_none());
        rows[0].available = true;
        rows[0].incomplete = true;
        assert!(super::party::split(&rows).is_none());
    }
    Ok(())
}

#[test]
fn party_prices_changed_while_pending_never_publish_stale_settlements() -> Result<(), &'static str>
{
    use oteryn_client_runtime::analyser::party::{Member, encode_reply};
    let mut panel = Panel {
        selected: true,
        tool: Tool::Party,
        ..Default::default()
    };
    let command = super::party::request(&mut panel).ok_or("request")?;
    assert_eq!((command.capability, command.kind), (10, 735));
    assert!(super::party::request(&mut panel).is_none());
    assert!(super::set_item_price(&mut panel, "7", "100"));
    let reply = oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        payload: encode_reply(&[Member {
            handle: 1,
            name: "Scout".into(),
            available: true,
            ..Default::default()
        }])?,
    };
    super::party::result(&mut panel, &reply);
    assert!(panel.party.is_empty());
    assert!(!panel.party_pending);
    assert!(panel_text(&panel).contains("Prices changed"));
    super::party::request(&mut panel).ok_or("retry")?;
    super::party::result(&mut panel, &reply);
    assert_eq!(panel.party.len(), 1);
    super::party::request(&mut panel).ok_or("refresh")?;
    assert!(!panel_text(&panel).contains("Equal balance split"));
    let refused = oteryn_client_runtime::raw_feature::GatedCommandResult {
        status: oteryn_client_runtime::CommandStatus::Rejected,
        payload: vec![],
        ..reply
    };
    super::party::result(&mut panel, &refused);
    assert_eq!(panel.party.len(), 1);
    assert!(!panel_text(&panel).contains("Equal balance split"));
    Ok(())
}

#[test]
fn local_reset_keeps_inflight_party_query_until_its_server_interval_finishes()
-> Result<(), &'static str> {
    let mut panel = Panel {
        selected: true,
        kills: 3,
        ..Default::default()
    };
    super::party::request(&mut panel).ok_or("query")?;
    reset(&mut panel);
    assert_eq!(panel.kills, 0);
    assert!(panel.party_pending);
    assert!(super::party::request(&mut panel).is_none());
    let reply = oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        payload: oteryn_client_runtime::analyser::party::encode_reply(&[
            oteryn_client_runtime::analyser::party::Member {
                handle: 1,
                name: "Scout".into(),
                available: true,
                kills: 3,
                ..Default::default()
            },
        ])?,
    };
    super::party::result(&mut panel, &reply);
    assert_eq!(panel.party[0].kills, 3);
    assert!(!panel.party_pending);
    recover(&mut panel);
    assert!(panel.party.is_empty());
    Ok(())
}

#[test]
fn party_rounding_agrees_for_viewers_with_different_opaque_handles() -> Result<(), &'static str> {
    use oteryn_client_runtime::analyser::party::Member;
    for (payer, receiver) in [(1, 2), (9, 3)] {
        let rows = vec![
            Member {
                handle: payer,
                name: "Zed".into(),
                available: true,
                loot_value: 1,
                ..Default::default()
            },
            Member {
                handle: receiver,
                name: "Ari".into(),
                available: true,
                ..Default::default()
            },
        ];
        assert_eq!(
            super::party::split(&rows).ok_or("split")?,
            vec![super::party::Transfer {
                from: payer,
                to: receiver,
                gold: 1
            }]
        );
    }
    Ok(())
}

#[test]
fn t107_session_shows_clock_xp_per_hour_and_profit_balance() {
    use oteryn_client_runtime::analyser::AnalyserFact;
    let mut panel = Panel {
        selected: true,
        tool: Tool::Session,
        ..Default::default()
    };
    apply_at(
        &mut panel,
        &[
            AnalyserFact::Experience {
                raw: 500,
                gained: 750,
            },
            AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![],
                gold: 900,
            },
        ],
        0,
    );
    let text = super::view::session_text_at(&panel, 3725);
    for expected in [
        "Session clock: 1:02:05",
        "Elapsed: 3725 seconds",
        "XP/h: 724",
        "Raw XP/h: 483",
        "Priced balance: 900 gold",
        "Priced balance/h: 869 gold",
    ] {
        assert!(text.contains(expected), "missing {expected}: {text}");
    }
    assert!(super::view::session_text_at(&panel, 0).contains("Session clock: 0:00:00"));
}

#[test]
fn parity_a_current_combat_rates_expire_without_erasing_session_totals() -> Result<(), &'static str>
{
    use crate::analyser::protocol::{AnalyserFact, AnalyserImpact, apply_at};
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let value = std::num::NonZeroU32::MIN.saturating_add(99);
    let damage = oteryn_client_runtime::analyser::decode_analyser_facts(&[
        10, 8, 34, 6, 8, 1, 16, 100, 24, 2,
    ])
    .map_err(|_| "damage wire")?;
    let element = damage
        .iter()
        .find_map(|fact| match fact {
            AnalyserFact::Impact(AnalyserImpact::Damage { element, .. }) => Some(*element),
            _ => None,
        })
        .ok_or("damage fact")?;
    apply_at(
        &mut panel,
        &[
            AnalyserFact::Impact(AnalyserImpact::Healing(value)),
            AnalyserFact::Impact(AnalyserImpact::Damage { value, element }),
            AnalyserFact::DamageInput {
                value,
                element,
                source: oteryn_client_runtime::analyser::AnalyserDamageSource::Player,
            },
        ],
        100,
    );
    let initial = crate::analyser::view::impact_text(&panel, 100);
    assert!(
        initial
            .lines()
            .any(|line| line == "DPS: 100.00 | HPS: 100.00")
    );
    let fresh = crate::analyser::view::impact_text(&panel, 101);
    assert!(
        fresh.lines().any(|line| line == "DPS: 50.00 | HPS: 50.00"),
        "{fresh}"
    );
    let expired = crate::analyser::view::impact_text(&panel, 111);
    assert!(expired.contains("HPS: 0.00"), "{expired}");
    assert_eq!(
        (panel.damage, panel.healing, panel.received),
        (100, 100, 100)
    );
    assert!(expired.contains("DPS: 0.00"));
    assert!(crate::analyser::view::input_text(&panel, 100).contains("Incoming DPS: 100.00"));
    assert!(crate::analyser::view::input_text(&panel, 101).contains("Incoming DPS: 50.00"));
    assert!(crate::analyser::view::input_text(&panel, 104).contains("Incoming DPS: 0.00"));
    Ok(())
}

#[test]
fn healing_rate_uses_the_same_duration_before_and_after_a_current_second_sample() {
    use crate::analyser::protocol::{AnalyserFact, AnalyserImpact, apply_at};
    use std::num::NonZeroU32;

    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    apply_at(
        &mut panel,
        &[AnalyserFact::Impact(AnalyserImpact::Healing(
            NonZeroU32::MIN.saturating_add(99),
        ))],
        0,
    );
    let before = super::view::outgoing_text(&panel, 1, Tool::Healing);
    apply_at(
        &mut panel,
        &[AnalyserFact::Impact(AnalyserImpact::Healing(
            NonZeroU32::MIN.saturating_add(1),
        ))],
        1,
    );
    let after = super::view::outgoing_text(&panel, 1, Tool::Healing);
    assert!(before.lines().any(|line| line == "HPS: 50.00"), "{before}");
    assert!(after.lines().any(|line| line == "HPS: 51.00"), "{after}");
}

#[test]
fn expired_buckets_do_not_change_combat_report_rates() -> Result<(), &'static str> {
    use crate::analyser::protocol::{AnalyserFact, AnalyserImpact, apply_at};
    let damage = oteryn_client_runtime::analyser::decode_analyser_facts(&[
        10, 8, 34, 6, 8, 1, 16, 100, 24, 2,
    ])
    .map_err(|_| "damage wire")?;
    let [AnalyserFact::Impact(AnalyserImpact::Damage { value, element })] = damage.as_slice()
    else {
        return Err("damage fact");
    };
    let incoming = [AnalyserFact::DamageInput {
        value: *value,
        element: *element,
        source: oteryn_client_runtime::analyser::AnalyserDamageSource::Player,
    }];

    for first in [0, 1] {
        let mut panel = Panel {
            selected: true,
            ..Default::default()
        };
        apply_at(&mut panel, &damage, first);
        apply_at(&mut panel, &incoming, first);
        apply_at(&mut panel, &damage, 11);
        apply_at(&mut panel, &incoming, 11);

        let outgoing = super::view::outgoing_text(&panel, 11, Tool::Damage);
        assert!(
            outgoing.lines().any(|line| line == "DPS: 100.00"),
            "{outgoing}"
        );
        let impact = super::view::impact_text(&panel, 11);
        assert!(
            impact.lines().any(|line| line == "DPS: 100.00 | HPS: 0.00"),
            "{impact}"
        );
        let input = super::view::input_text(&panel, 11);
        assert!(
            input.lines().any(|line| line == "Incoming DPS: 100.00"),
            "{input}"
        );
    }
    Ok(())
}

#[test]
fn supply_sell_quotes_are_distinct_from_loot_and_manual_prices() -> Result<(), &'static str> {
    use oteryn_client_runtime::{
        CommandStatus,
        analyser::{AnalyserItemCount, ItemInfo, decode_npc_price_request, encode_npc_prices},
        raw_feature::GatedCommandResult,
    };
    let mut panel = Panel {
        selected: true,
        open: true,
        ..Default::default()
    };
    panel.capabilities.npc_prices = true;
    panel.item_info.insert(
        6,
        ItemInfo {
            item_type: 6,
            name: "Bandage".into(),
            coin_worth: 0,
        },
    );
    apply_at(
        &mut panel,
        &[AnalyserFact::SupplyUsed(AnalyserItemCount {
            item_type: std::num::NonZeroU32::new(6).ok_or("item")?,
            count: std::num::NonZeroU16::new(3).ok_or("count")?,
        })],
        0,
    );
    assert!(catalogue_progress(&panel).is_some());
    let request = catalogue_request(&mut panel).ok_or("sell request")?;
    assert_eq!(decode_npc_price_request(&request.payload)?, (vec![6], true));
    assert!(catalogue_request(&mut panel).is_none());
    assert!(npc_prices_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_npc_prices(&[(6, Some(7))])?
        }
    ));
    assert_eq!(panel.supply_cost(), 21);
    assert!(panel.npc_prices.is_empty());
    assert!(catalogue_progress(&panel).is_none());
    panel.supply_prices.insert(6, 5);
    assert_eq!(panel.supply_cost(), 15);
    Ok(())
}
