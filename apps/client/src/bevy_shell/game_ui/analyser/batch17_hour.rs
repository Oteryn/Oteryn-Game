//! One hour of hunting frames over a real session, read in the docked analysers that the player's
//! mouse opened. Only the start of the analysers' clock is moved.
use super::super::{Overlay, Selector, widgets::Reading};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        hud_panes::{Side, SidebarArrow},
        live_client_tests::batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::*;
use oteryn_client_ui::analyser::Tool;
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    analyser::{
        AnalyserFact, AnalyserImpact, CAPABILITY_ANALYSER_V1, DELTA_TYPE_ANALYSER_FACTS_V1,
        SNAPSHOT_TYPE_ANALYSER_V1, STATE_DOMAIN_ACTOR_ANALYSER, encode_analyser_facts,
    },
};
use std::{
    collections::BTreeMap,
    num::NonZeroU32,
    time::{Duration, Instant},
};

const TOOLS: [Tool; 3] = [Tool::Session, Tool::Loot, Tool::Xp];
/// How long after the set time the reports may still be read, in seconds.
const LATE: u64 = 60;

/// One kill with its experience, gold and the hit that made it.
struct Hunt {
    minute: u64,
    raw: u64,
    gained: u64,
    gold: u64,
    damage: u32,
}

const HUNTS: [Hunt; 3] = [
    Hunt {
        minute: 10,
        raw: 1200,
        gained: 1800,
        gold: 40,
        damage: 250,
    },
    Hunt {
        minute: 30,
        raw: 2100,
        gained: 3150,
        gold: 75,
        damage: 430,
    },
    Hunt {
        minute: 50,
        raw: 900,
        gained: 1350,
        gold: 12,
        damage: 95,
    },
];

/// A batch as AnalyserStreams::take_batch of the core dispatch's gameplay_transport/analyser.rs
/// hands it to the session.
fn batch(hunt: &Hunt) -> TestResult<Vec<u8>> {
    let race = Some(NonZeroU32::MIN);
    encode_analyser_facts(&[
        AnalyserFact::Impact(AnalyserImpact::Damage {
            value: NonZeroU32::new(hunt.damage).ok_or("no damage")?,
            element: DamageElement::Physical,
        }),
        AnalyserFact::Kill { race },
        AnalyserFact::Experience {
            raw: hunt.raw,
            gained: hunt.gained,
        },
        AnalyserFact::KillLoot {
            race,
            corpse_items: Vec::new(),
            gold: hunt.gold,
        },
    ])
    .map_err(|error| fault(error).into())
}

/// The visible rows of the docked report of this tool: each value by its label.
fn rows(app: &mut App, tool: Tool) -> BTreeMap<String, String> {
    let world = app.world_mut();
    let mut values = world.query_filtered::<(Entity, &Text, &InheritedVisibility), With<Reading>>();
    values
        .iter(world)
        .filter(|(_, _, visibility)| visibility.get())
        .filter(|(value, ..)| {
            let mut above = Some(*value);
            while let Some(entity) = above {
                if let Some(overlay) = world.get::<Overlay>(entity) {
                    return overlay.0 == tool;
                }
                above = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            false
        })
        .filter_map(|(value, text, _)| {
            let row = world.get::<ChildOf>(value)?.parent();
            let label = *world.get::<Children>(row)?.first()?;
            let label = world.get::<Text>(label)?.0.trim_end_matches(':').to_owned();
            Some((label, text.0.clone()))
        })
        .collect()
}

/// The rows that a report must show, with its values after `seconds` of measurement.
fn expected(tool: Tool, hunts: &[Hunt], seconds: u64) -> Vec<(&'static str, String)> {
    let sum = |value: fn(&Hunt) -> u64| hunts.iter().map(value).sum::<u64>();
    let hourly = |value: u64| value * 3600 / seconds;
    let (raw, gained) = (sum(|hunt| hunt.raw), sum(|hunt| hunt.gained));
    let (gold, damage) = (sum(|hunt| hunt.gold), sum(|hunt| u64::from(hunt.damage)));
    let kills = sum(|_| 1);
    match tool {
        Tool::Xp => vec![
            ("Raw XP Gain", raw.to_string()),
            ("XP Gain", gained.to_string()),
            ("Raw XP/h", hourly(raw).to_string()),
            ("XP/h", hourly(gained).to_string()),
        ],
        // The loot analyser measures the last hour: from then on the rate is the value itself.
        Tool::Loot => vec![
            ("Gold Value", format!("{gold} gp")),
            (
                "Per Hour",
                format!("{} gp", gold * 3600 / seconds.min(3600)),
            ),
        ],
        _ => vec![
            (
                "Session",
                format!(
                    "{}:{:02}:{:02}",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                ),
            ),
            ("XP Gain", gained.to_string()),
            ("XP/h", hourly(gained).to_string()),
            ("Loot", format!("{gold} gp")),
            ("Balance", format!("{gold} gp")),
            ("Damage", damage.to_string()),
            ("Damage/h", hourly(damage).to_string()),
            ("Kills", kills.to_string()),
            ("Kills/h", hourly(kills).to_string()),
        ],
    }
}

/// Sets how long the analysers have measured.
fn measured(played: &Played, minute: u64) -> TestResult {
    let start = Instant::now()
        .checked_sub(Duration::from_secs(minute * 60))
        .ok_or("the clock of the machine is too young")?;
    played.client.link()?.set_analyser_start_for_test(start);
    Ok(())
}

/// Every report shows these hunts, at a time shortly after this minute.
fn read(played: &mut Played, hunts: &[Hunt], minute: u64) -> TestResult {
    for tool in TOOLS {
        let mut last = BTreeMap::new();
        played
            .client
            .wait(tool.title(), |app| {
                last = rows(app, tool);
                (minute * 60..minute * 60 + LATE).any(|seconds| {
                    expected(tool, hunts, seconds)
                        .iter()
                        .all(|(label, value)| last.get(*label) == Some(value))
                })
            })
            .map_err(|error| format!("{error}; minute {minute}, rows {last:?}"))?;
    }
    Ok(())
}

#[test]
fn an_hour_of_hunting_shows_its_totals_and_experience_per_hour() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_ANALYSER_V1],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_ACTOR_ANALYSER,
                    revision: 1,
                    snapshot_type: SNAPSHOT_TYPE_ANALYSER_V1,
                    payload: &[],
                }],
                |_, _| Ok(Answer::reject(Vec::new())),
            )?;
            // Three reports and the list they are opened from fill more than one column.
            played
                .client
                .click("the arrow for a second sidebar", |app| {
                    let world = app.world_mut();
                    world
                        .query::<(Entity, &SidebarArrow)>()
                        .iter(world)
                        .find_map(|(entity, arrow)| {
                            (arrow.side == Side::Right && arrow.add).then_some(entity)
                        })
                })?;
            played.open("shell.analysers")?;
            for tool in TOOLS {
                let selector = |app: &mut App| {
                    let world = app.world_mut();
                    world
                        .query::<(Entity, &Selector)>()
                        .iter(world)
                        .find_map(|(entity, selector)| (selector.0 == tool).then_some(entity))
                };
                played.client.scroll_sidebar_to(tool.title(), selector)?;
                played.client.click(tool.title(), selector)?;
                played
                    .client
                    .wait("the docked report", |app| !rows(app, tool).is_empty())?;
            }
            for (index, hunt) in HUNTS.iter().enumerate() {
                measured(&played, hunt.minute)?;
                let base = u64::try_from(index)? + 1;
                played.push(
                    STATE_DOMAIN_ACTOR_ANALYSER,
                    base,
                    DELTA_TYPE_ANALYSER_FACTS_V1,
                    batch(hunt)?,
                )?;
                read(&mut played, &HUNTS[..=index], hunt.minute)?;
            }
            measured(&played, 60)?;
            read(&mut played, &HUNTS, 60)?;
        }
        Ok(())
    })
}
