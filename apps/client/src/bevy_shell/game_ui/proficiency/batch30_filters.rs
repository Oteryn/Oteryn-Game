//! The weapon filters by the player's mouse, from the server's description of each weapon.
use super::window_clicks::{category, cells, listed};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    cyclopedia_character::{GeneralStats, TabExtension, TabView},
    weapon_proficiency::{
        COMMAND_TYPE_PROFICIENCY_BROWSE, COMMAND_TYPE_PROFICIENCY_CATALOGUE,
        ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
        ProficiencyPage, ProficiencyRow,
    },
};
use oteryn_session::test_support::wire::{
    cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1, CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, CharacterTab, vocation_id,
    },
    inspection::{
        CAPABILITY_INSPECTION_V1, COMMAND_TYPE_INSPECTION, InspectedItem, Reply, Request,
        decode_request, encode_reply, encode_request,
    },
};
use std::num::NonZeroU32;

struct Weapon {
    definition: NonZeroU32,
    name: &'static str,
    /// "Weapon Type", "Required Level" and "Professions" of the server's description.
    kind: &'static str,
    level: &'static str,
    professions: Option<&'static str>,
}

const SWORD: &str = "Sun Blade";
const AXE: &str = "Frost Axe";
const ROD: &str = "Oak Rod";
const WEAPONS: [Weapon; 3] = [
    Weapon {
        definition: NonZeroU32::MIN,
        name: SWORD,
        kind: "sword, two-handed",
        level: "25",
        professions: None,
    },
    Weapon {
        definition: NonZeroU32::MIN.saturating_add(640),
        name: AXE,
        kind: "axe",
        level: "8",
        professions: Some("knight, eliteknight"),
    },
    Weapon {
        definition: NonZeroU32::MIN.saturating_add(700),
        name: ROD,
        kind: "wand",
        level: "200",
        professions: Some("druid, elderdruid"),
    },
];

/// The description from the item dispatch's `inspection.rs` (`Request::Catalogue`).
fn described(payload: &[u8]) -> Result<Vec<u8>, String> {
    let Request::Catalogue(definition) = decode_request(payload).map_err(fault)? else {
        return Err("no question for a weapon".into());
    };
    let weapon = WEAPONS
        .iter()
        .find(|weapon| weapon.definition.get() == definition)
        .ok_or("unknown weapon")?;
    let mut attributes = vec![
        ("Weapon Type".to_owned(), weapon.kind.to_owned()),
        ("Required Level".to_owned(), weapon.level.to_owned()),
    ];
    attributes.extend(
        weapon
            .professions
            .map(|names| ("Professions".to_owned(), names.to_owned())),
    );
    encode_reply(&Reply {
        status: 1,
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: definition,
            count: 1,
            tier: 0,
            name: weapon.name.into(),
            attributes,
        }],
        requests: Vec::new(),
        catalogue: None,
    })
    .map_err(fault)
}

fn catalogue() -> Option<Vec<u8>> {
    ProficiencyCataloguePage {
        offset: 0,
        total: 3,
        entries: WEAPONS
            .iter()
            .map(|weapon| ProficiencyCatalogueEntry {
                definition: weapon.definition.get(),
                weapon: "test:weapon".into(),
                name: weapon.name.into(),
                experience: 0,
                thresholds: [100, 500, 1500, 4000, 9000, 18000, 32000, 50000, 80000],
                levels: vec![ProficiencyCatalogueLevel {
                    selected: None,
                    perks: vec!["Attack +1".into()],
                }],
            })
            .collect(),
    }
    .encode()
}

fn rows() -> Option<Vec<u8>> {
    ProficiencyPage {
        offset: 0,
        total: 3,
        rows: WEAPONS
            .iter()
            .map(|weapon| ProficiencyRow {
                definition: weapon.definition,
                name: weapon.name.into(),
                experience: 0,
                level: 0,
                selections: vec![None],
            })
            .collect(),
    }
    .encode()
}

/// The server of a druid of level 100. It refuses the first question about the axe, as it does
/// when the questions come too fast.
fn server(kind: u32, payload: &[u8], refused: &mut bool) -> Result<Answer, String> {
    let reply = match kind {
        COMMAND_TYPE_PROFICIENCY_CATALOGUE => catalogue().ok_or("the catalogue")?,
        COMMAND_TYPE_PROFICIENCY_BROWSE => rows().ok_or("the rows")?,
        COMMAND_TYPE_INSPECTION => {
            if payload == question(AXE)? && !std::mem::replace(refused, true) {
                return Ok(Answer::reject(Vec::new()));
            }
            described(payload)?
        }
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
            if payload.first() == Some(&(CharacterTab::GeneralStats as u8)) =>
        {
            TabView::GeneralStats(GeneralStats {
                level: 100,
                ..GeneralStats::default()
            })
            .encode_extended(&TabExtension {
                vocation_id: vocation_id("druid"),
                deaths: None,
            })
            .map_err(fault)?
        }
        _ => return Ok(Answer::reject(Vec::new())),
    };
    Ok(Answer::accept(reply))
}

fn question(name: &str) -> Result<Vec<u8>, String> {
    let weapon = WEAPONS
        .iter()
        .find(|weapon| weapon.name == name)
        .ok_or("unknown weapon")?;
    encode_request(Request::Catalogue(weapon.definition.get())).map_err(fault)
}

/// Waits until the list shows exactly these weapons, a cell for each.
fn lists(played: &mut Played, wanted: &[&str]) -> TestResult {
    played.wait(&format!("the weapons {wanted:?}"), |app| {
        let shown = listed(app);
        cells(app) == wanted.len()
            && shown.len() == wanted.len()
            && wanted
                .iter()
                .all(|name| shown.iter().any(|weapon| weapon == name))
    })
}

#[test]
fn each_weapon_filter_lists_the_weapons_the_server_describes_and_can_be_undone() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(
                size,
                &[
                    4,
                    6,
                    CAPABILITY_INSPECTION_V1,
                    195,
                    CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                    CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
                ],
                &[],
                move |kind, payload| server(kind, payload, &mut refused),
            )?;
            let all = [SWORD, AXE, ROD];
            played.open("proficiency")?;
            lists(&mut played, &all)?;
            // Without a filter only the shown weapon, the first by name, is asked about.
            assert_eq!(played.sent(COMMAND_TYPE_INSPECTION)?, question(AXE)?);
            assert!(played.unread(COMMAND_TYPE_INSPECTION).is_empty());

            // The filter asks again for the weapon whose question was refused.
            category(&mut played, "Weapons: Axes")?;
            for name in [AXE, SWORD, ROD] {
                assert_eq!(played.sent(COMMAND_TYPE_INSPECTION)?, question(name)?);
            }
            lists(&mut played, &[AXE])?;
            // The axe is not for a druid.
            played.reads("Perks are inactive because you don't meet the requirements")?;
            let world = played.client.app.world_mut();
            let white = world
                .query_filtered::<(&Text, &TextColor), With<bevy::ui::widget::TextShadow>>()
                .iter(world)
                .any(|(text, color)| {
                    text.0.starts_with("Perks are inactive") && color.0 == Color::WHITE
                });
            assert!(white, "the warning is white with a dark shade");

            let steps: [(&str, &[&str]); 6] = [
                ("Weapons: Clubs", &[]),
                ("Weapons: Distance", &[]),
                ("Weapons: Swords", &[SWORD]),
                ("Weapons: Fist", &[]),
                ("Weapons: Wands", &[ROD]),
                ("Weapons: All", &all),
            ];
            for (option, wanted) in steps {
                category(&mut played, option)?;
                lists(&mut played, wanted).map_err(|error| format!("after {option:?}: {error}"))?;
            }
            let steps: [(&str, &[&str]); 7] = [
                ("1H", &[AXE, ROD]),
                // One hand and two hands exclude each other.
                ("2H", &[SWORD]),
                ("2H", &all),
                ("Level", &[SWORD, AXE]),
                ("Voc.", &[]),
                ("Level", &[ROD]),
                ("Voc.", &all),
            ];
            for (button, wanted) in steps {
                played.press(button)?;
                lists(&mut played, wanted).map_err(|error| format!("after {button:?}: {error}"))?;
            }
            // Every weapon is known by now.
            assert!(played.unread(COMMAND_TYPE_INSPECTION).is_empty());
        }
        Ok(())
    })
}
