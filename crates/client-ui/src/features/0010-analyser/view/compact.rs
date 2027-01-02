//! Short numeric rows use the same confirmed interval and valuation as the full report.
use super::view::{clock_text, rate, report_elapsed};
use super::{
    Panel, Tool,
    state::{HOUR_SECONDS, eta_seconds, per_hour},
};

pub fn compact_rows(panel: Panel, polish: bool) -> Vec<(&'static str, String)> {
    compact_with_history(panel, polish).0
}
pub type ImpactHistory = [Vec<u64>; 2];
pub fn compact_with_history(
    mut panel: Panel,
    polish: bool,
) -> (Vec<(&'static str, String)>, ImpactHistory) {
    if !panel.selected {
        return Default::default();
    }
    if let Some(mut report) = panel.reports.remove(panel.tool.key()) {
        report.swap(&mut panel);
    }
    let now = panel.clock.seconds();
    // Slot 0 follows the selected report. Impact also shows healing in slot 1.
    let charts = match panel.tool {
        Tool::Impact => [
            panel.damage_chart.values(now),
            panel.healing_chart.values(now),
        ],
        Tool::Loot => [panel.loot_values(now), Vec::new()],
        Tool::Supply => [panel.supply_values(now), Vec::new()],
        Tool::Input => [panel.received_chart.values(now), Vec::new()],
        Tool::Xp => [panel.xp_chart.values(now), Vec::new()],
        Tool::Damage => [panel.damage_chart.values(now), Vec::new()],
        Tool::Healing => [panel.healing_chart.values(now), Vec::new()],
        _ => Default::default(),
    };
    (rows_at(&panel, now, polish), charts)
}

fn rows_at(p: &Panel, now: u64, polish: bool) -> Vec<(&'static str, String)> {
    let elapsed = report_elapsed(p, now, p.tool);
    let l = |en: &'static str, pl: &'static str| if polish { pl } else { en };
    let xp = || (l("XP Gain", "Zdobyte PD"), p.gained_xp.to_string());
    let hourly = || {
        (
            l("XP/h", "PD/h"),
            per_hour(p.gained_xp, elapsed).to_string(),
        )
    };
    let raw_xp = || (l("Raw XP Gain", "Bazowe PD"), p.raw_xp.to_string());
    let raw_hourly = || {
        (
            l("Raw XP/h", "Bazowe PD/h"),
            per_hour(p.raw_xp, elapsed).to_string(),
        )
    };
    let damage = || (l("Damage", "Obrażenia"), p.damage.to_string());
    let healing = || (l("Healing", "Leczenie"), p.healing.to_string());
    let impact = |index: usize, value| {
        if p.display.impact_session {
            rate(value, elapsed)
        } else {
            p.recent[index].rate(now, 10)
        }
    };
    match p.tool {
        Tool::Xp => {
            let time = p.goal_xp.and_then(|goal| {
                eta_seconds(goal.saturating_sub(p.gained_xp), p.gained_xp, elapsed)
            });
            let raw = p.display.visible(super::display::Section::RawXp);
            let mut rows = Vec::with_capacity(5);
            if raw {
                rows.push(raw_xp());
            }
            rows.push(xp());
            if raw {
                rows.push(raw_hourly());
            }
            rows.push(hourly());
            // The analyser knows the configured XP goal, not the next level threshold.
            rows.push((
                l("To goal", "Do celu"),
                time.map(clock_text).unwrap_or_else(|| "-".into()),
            ));
            rows
        }
        Tool::Loot | Tool::Supply => {
            let (value, seconds) = if p.tool == Tool::Loot {
                (p.rolling_loot_value(now), elapsed.min(HOUR_SECONDS))
            } else {
                (p.supply_cost(), elapsed)
            };
            vec![
                (l("Gold Value", "Wartość"), format!("{value} gp")),
                (
                    l("Per Hour", "Na godzinę"),
                    format!("{} gp", per_hour(value, seconds)),
                ),
            ]
        }
        Tool::Input => vec![
            (l("Received", "Otrzymano"), p.received.to_string()),
            (
                "DPS",
                if p.display.input_session {
                    rate(p.received, elapsed)
                } else {
                    p.recent[2].rate(now, 3)
                },
            ),
            (l("Max-DPS", "Maks. DPS"), p.recent[2].peak()),
        ],
        Tool::Impact => vec![
            damage(),
            ("DPS", impact(0, p.damage)),
            (l("Max-DPS", "Maks. DPS"), p.recent[0].peak()),
            (l("Highest hit", "Maks. cios"), p.impact_high[0].to_string()),
            healing(),
            ("HPS", impact(1, p.healing)),
            (l("Max-HPS", "Maks. HPS"), p.recent[1].peak()),
            (
                l("Highest heal", "Maks. leczenie"),
                p.impact_high[1].to_string(),
            ),
        ],
        Tool::Damage => vec![damage(), ("DPS", rate(p.damage, elapsed))],
        Tool::Healing => vec![healing(), ("HPS", rate(p.healing, elapsed))],
        Tool::Session | Tool::Hunting | Tool::Overview => {
            let loot = p.loot_value();
            let cost = p.supply_cost();
            let mut rows = vec![
                (l("Session", "Sesja"), clock_text(elapsed)),
                xp(),
                hourly(),
                (l("Loot", "Łup"), format!("{loot} gp")),
                (l("Supplies", "Koszty"), format!("{cost} gp")),
                (
                    l("Balance", "Bilans"),
                    format!("{} gp", i128::from(loot) - i128::from(cost)),
                ),
                damage(),
            ];
            if p.tool == Tool::Hunting && p.display.visible(super::display::Section::HuntingRawXp) {
                rows.insert(2, raw_hourly());
                rows.insert(1, raw_xp());
            }
            if p.tool == Tool::Overview {
                rows.push(healing());
                return rows;
            }
            rows.extend([
                (
                    l("Damage/h", "Obrażenia/h"),
                    per_hour(p.damage, elapsed).to_string(),
                ),
                healing(),
                (
                    l("Healing/h", "Leczenie/h"),
                    per_hour(p.healing, elapsed).to_string(),
                ),
                (l("Kills", "Zabicia"), p.kills.to_string()),
                (
                    l("Kills/h", "Zabicia/h"),
                    per_hour(p.kills, elapsed).to_string(),
                ),
            ]);
            rows
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hourly_and_eta_follow_interval_and_locale() {
        let p = Panel {
            tool: Tool::Xp,
            raw_xp: 100,
            gained_xp: 150,
            goal_xp: Some(300),
            ..Default::default()
        };
        assert_eq!(
            rows_at(&p, 60, true),
            vec![
                ("Bazowe PD", "100".to_string()),
                ("Zdobyte PD", "150".to_string()),
                ("Bazowe PD/h", "6000".to_string()),
                ("PD/h", "9000".to_string()),
                ("Do celu", "0:01:00".to_string())
            ]
        );
        assert_eq!(rows_at(&p, 0, false)[4].1, "-");
    }
    #[test]
    fn uses_selected_report_instead_of_session_totals() {
        let mut p = Panel {
            selected: true,
            tool: Tool::Xp,
            gained_xp: 100,
            ..Default::default()
        };
        p.reports.entry(Tool::Xp.key()).or_default().gained_xp = 7;
        assert_eq!(compact_rows(p, false)[1].1, "7");
        assert!(compact_rows(Panel::default(), false).is_empty());
    }

    #[test]
    fn raw_xp_toggle_does_not_change_credited_experience() {
        let mut p = Panel {
            tool: Tool::Xp,
            raw_xp: 80,
            gained_xp: 120,
            ..Default::default()
        };
        p.display
            .hidden
            .insert(super::super::display::Section::RawXp);
        assert_eq!(
            rows_at(&p, 120, false),
            vec![
                ("XP Gain", "120".into()),
                ("XP/h", "3600".into()),
                ("To goal", "-".into())
            ]
        );
    }

    #[test]
    fn the_hunt_shows_raw_experience_only_when_the_player_asks_for_it() {
        let mut p = Panel {
            tool: Tool::Hunting,
            raw_xp: 80,
            gained_xp: 120,
            ..Default::default()
        };
        let names = |p: &Panel| -> Vec<_> {
            let rows = rows_at(p, 120, false);
            rows.into_iter().take(5).map(|(name, _)| name).collect()
        };
        assert_eq!(names(&p)[..3], ["Session", "XP Gain", "XP/h"]);
        p.display
            .hidden
            .insert(super::super::display::Section::HuntingRawXp);
        assert_eq!(
            names(&p),
            ["Session", "Raw XP Gain", "XP Gain", "Raw XP/h", "XP/h"]
        );
        assert!(rows_at(&p, 120, false).contains(&("Raw XP/h", "2400".into())));
    }

    #[test]
    fn the_highest_rates_stay_when_the_fight_ends() {
        let mut p = Panel::default();
        for (second, value) in [(1, 30), (2, 50), (3, 10)] {
            p.recent[0].measure(second, value, 10);
            p.recent[2].measure(second, value, 3);
        }
        p.tool = Tool::Impact;
        let rows = rows_at(&p, 60, false);
        assert_eq!(rows[1], ("DPS", "0.00".into()));
        assert_eq!(rows[2], ("Max-DPS", "40.00".into()));
        assert_eq!(rows[6], ("Max-HPS", "0.00".into()));
        p.tool = Tool::Input;
        assert_eq!(rows_at(&p, 60, false)[2], ("Max-DPS", "40.00".into()));
    }

    fn sample() -> Panel {
        let mut p = Panel {
            selected: true,
            damage: 120,
            healing: 20,
            kills: 3,
            gained_xp: 100,
            gold: 4,
            ..Default::default()
        };
        p.item_info.insert(
            6,
            oteryn_client_runtime::analyser::ItemInfo {
                item_type: 6,
                name: "Bandage".into(),
                coin_worth: 0,
            },
        );
        p.supply_prices.insert(6, 7);
        let supply = p.supply.entry(6).or_default();
        supply.count = 2;
        supply.history.add(0, 2);
        p
    }
    #[test]
    fn hunt_and_session_use_elapsed_since_reset_and_signed_costs() {
        let mut p = sample();
        p.reset_at.fill(60);
        for tool in [Tool::Session, Tool::Hunting] {
            p.tool = tool;
            let rows = rows_at(&p, 180, true);
            for (name, value) in [
                ("Sesja", "0:02:00"),
                ("PD/h", "3000"),
                ("Bilans", "-10 gp"),
                ("Obrażenia/h", "3600"),
                ("Leczenie/h", "600"),
                ("Zabicia/h", "90"),
            ] {
                assert!(rows.contains(&(name, value.into())), "{name}");
            }
            assert!(rows_at(&p, 60, false).contains(&("Damage/h", "0".into())));
        }
    }
    #[test]
    fn charts_use_confirmed_values_and_independent_report_history() {
        let mut p = sample();
        p.damage_chart.add(0, 120);
        p.healing_chart.add(0, 20);
        p.received_chart.add(0, 15);
        p.gold_chart.add(0, 4);
        p.xp_chart.add(0, 100);
        p.reports
            .entry(Tool::Xp.key())
            .or_default()
            .xp_chart
            .add(0, 7);
        for (tool, value) in [
            (Tool::Xp, 7),
            (Tool::Loot, 4),
            (Tool::Supply, 14),
            (Tool::Input, 15),
            (Tool::Damage, 120),
            (Tool::Healing, 20),
        ] {
            p.tool = tool;
            assert_eq!(
                compact_with_history(p.clone(), false).1,
                [vec![value], vec![]],
                "{tool:?}"
            );
        }
        p.tool = Tool::Impact;
        assert_eq!(compact_with_history(p, false).1, [vec![120], vec![20]]);
    }
}
