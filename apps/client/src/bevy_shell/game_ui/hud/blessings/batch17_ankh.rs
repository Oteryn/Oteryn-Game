//! The blessings of the inventory widget opened by the player's mouse over a real session.
use super::super::{BLESSINGS, source::DISABLED_TEXT_COLOR};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::{
        art::ArtSlot,
        live_client_tests::{
            batch17_script::{Answer, Played, fault},
            layout::place,
        },
    },
};
use bevy::prelude::*;
use oteryn_client_runtime::cyclopedia_character::{StoreSummary, TabView};

const HISTORY: &str = "blessings.history.toggle";
const CHARACTER_TAB: u32 = 388;
/// The tab that carries the blessings: tab 6 of the own character, first page of twenty rows.
const STORE_SUMMARY: [u8; 4] = [6, 0, 0, 20];
/// The HUD's own read of the stamina (`stamina_command` in play/resource_hud.rs): tab 1, first
/// page of one row, on entering the game and every thirty seconds after that.
const HUD_STAMINA: [u8; 4] = [1, 0, 0, 1];
/// The HUD's own read of the offence values: tab 8, first page of one row.
const HUD_OFFENCE: [u8; 4] = [8, 0, 0, 1];
/// The HUD's own read of the defence values: tab 9, first page of one row.
const HUD_DEFENCE: [u8; 4] = [9, 0, 0, 1];
/// The HUD's own read of the other values: tab 10, first page of one row.
const HUD_MISC: [u8; 4] = [10, 0, 0, 1];
/// In the server's order, one from the middle of the catalogue and the last one.
const HELD: [(&str, &str); 2] = [
    (
        "oteryn:blessing.the_fire_of_the_suns",
        "The Fire of the Suns",
    ),
    ("oteryn:blessing.twist_of_fate", "Twist of Fate"),
];

/// The Character tab reply of the progression dispatch's gameplay_transport/
/// cyclopedia_character.rs. The first request is refused, as during a character's fence change.
pub(super) fn blessing_server(
    kind: u32,
    payload: &[u8],
    refused: &mut bool,
) -> Result<Answer, String> {
    if kind != CHARACTER_TAB || payload != STORE_SUMMARY || !std::mem::replace(refused, true) {
        return Ok(Answer::reject(Vec::new()));
    }
    TabView::StoreSummary(StoreSummary {
        blessings: HELD.map(|(key, _)| key.to_owned()).into(),
        permanent_prey_slots: 0,
        prey_wildcards: 0,
        hirelings: 0,
        purchased_furniture: None,
    })
    .encode()
    .map(Answer::accept)
    .map_err(fault)
}

/// The next Character tab request, apart from the HUD's own reads, is for the blessings.
pub(super) fn blessings_asked(played: &mut Played) -> TestResult {
    let mut asked = played.sent(CHARACTER_TAB)?;
    while [HUD_STAMINA, HUD_OFFENCE, HUD_DEFENCE, HUD_MISC]
        .iter()
        .any(|own| asked == own)
    {
        asked = played.sent(CHARACTER_TAB)?;
    }
    assert_eq!(asked, STORE_SUMMARY);
    Ok(())
}

/// Clicks the Blessings button of the inventory widget.
pub(super) fn toggle(played: &mut Played) -> TestResult {
    played.client.click("the Blessings button", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &ArtSlot)>()
            .iter(world)
            .find_map(|(entity, art)| (art.key == "inventory-blessings").then_some(entity))
    })
}

/// The visible icon of this blessing: its text and colour.
fn icon(app: &mut App, key: &str) -> Option<(String, Color)> {
    let entity = named(app, key)?;
    let world = app.world();
    if !world.get::<InheritedVisibility>(entity)?.get() {
        return None;
    }
    let text = world.get::<Text>(entity)?.0.clone();
    Some((text, world.get::<TextColor>(entity)?.0))
}

#[test]
fn a_held_blessing_is_lit_and_the_history_opens_in_its_place() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(size, &[6, 199], &[], move |kind, payload| {
                blessing_server(kind, payload, &mut refused)
            })?;
            toggle(&mut played)?;
            blessings_asked(&mut played)?;
            // The window tells the refusal in the place of the blessings.
            played
                .client
                .shown("the History button", |app| named(app, HISTORY))?;
            played.texts("the refusal", |texts| {
                texts
                    .iter()
                    .any(|text| text.contains("The server refused the blessings query"))
            })?;
            for (key, ..) in BLESSINGS.iter() {
                let key = format!("oteryn:blessing.{key}");
                assert_eq!(icon(&mut played.client.app, &key), None);
            }

            // Closed and opened again, the widget asks at once.
            toggle(&mut played)?;
            toggle(&mut played)?;
            blessings_asked(&mut played)?;
            played.client.wait("the owned blessings", |app| {
                icon(app, "oteryn:blessing.twist_of_fate").is_some()
            })?;
            for (key, short, _) in BLESSINGS.iter() {
                let key = format!("oteryn:blessing.{key}");
                let held = HELD.iter().any(|(held, _)| *held == key);
                let (text, colour) = icon(&mut played.client.app, &key)
                    .ok_or_else(|| format!("no icon of {key}"))?;
                let sign = if held { "+" } else { "-" };
                assert_eq!(text, format!("{sign} {short}"));
                assert_eq!(colour != DISABLED_TEXT_COLOR, held, "{key} is {colour:?}");
            }
            // The history takes the place of the blessings until the player goes back.
            let twist = |app: &mut App| {
                named(app, "oteryn:blessing.twist_of_fate")
                    .and_then(|icon| place(app.world(), icon))
                    .is_some_and(|place| place.width() > 0.)
            };
            played.client.click("History", |app| named(app, HISTORY))?;
            played.texts("the history without an event", |texts| {
                texts
                    .iter()
                    .any(|text| text.contains("has not sent the history"))
            })?;
            played.client.wait("no blessings", |app| !twist(app))?;
            played.client.click("Back", |app| named(app, HISTORY))?;
            played.client.wait("the blessings again", twist)?;
        }
        Ok(())
    })
}
