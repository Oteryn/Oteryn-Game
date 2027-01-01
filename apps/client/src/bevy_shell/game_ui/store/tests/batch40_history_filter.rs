//! The player narrows the purchase history to an offer and to a day.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::*;
use oteryn_client_runtime::discovery::store::{
    StoreHistoryEntry, StoreHistoryPage, encode_history_page,
};

const COMMAND: u32 = 501;
const POTION: &str = "Health Potion 125";
const SKULL: &str = "Mount Corpsefire Skull";

fn purchase(number: u8, offer: &str, at: u64) -> StoreHistoryEntry {
    let mut order_id = [number; 16];
    order_id[6] = 0x70;
    order_id[8] = 0x80;
    StoreHistoryEntry {
        order_id,
        offer_key: offer.into(),
        catalog_revision: "1".into(),
        price: 6,
        currency: "TIBIA_COIN".into(),
        purchased_at_unix_ms: at,
    }
}
/// Two potions ten days apart, and a mount of the later day.
fn serve(kind: u32) -> Result<Answer, String> {
    if kind != COMMAND {
        return Ok(Answer::reject(Vec::new()));
    }
    let page = StoreHistoryPage {
        total_pages: None,
        entries: vec![
            purchase(3, "store:mount:corpsefire-skull", 1_700_864_000_000),
            purchase(2, "store:health-potion-125", 1_700_864_000_000),
            purchase(1, "store:health-potion-125", 1_700_000_000_000),
        ],
        next_page_cursor: String::new(),
    };
    encode_history_page(&page)
        .map(Answer::accept)
        .map_err(fault)
}
fn named(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
}
fn write(played: &mut Played, field: usize, text: &str) -> TestResult {
    let name = format!("store.filter.{field}");
    played.client.click(&name, |app| named(app, &name))?;
    for letter in text.chars() {
        let letter = letter.to_string();
        played.client.type_text(&[(KeyCode::KeyX, &letter)])?;
    }
    played.press("Apply")
}
fn count(texts: &[String], title: &str) -> usize {
    texts.iter().filter(|text| *text == title).count()
}

#[test]
fn the_history_shows_only_the_typed_offer_and_days() -> TestResult {
    use crate::bevy_shell::game_ui::store::{SINCE, WORDS, offers};
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(size, &[154, 285], &[], |kind, _| serve(kind))?;
            played.client.wait("the history of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.discovery_panel().history.selected)
            })?;
            played.client.press_chord("Ctrl+Alt+H")?;
            played.texts("the three purchases", |texts| {
                count(texts, POTION) == 2 && count(texts, SKULL) == 1
            })?;

            write(&mut played, WORDS, "potion")?;
            played.texts("only the potions", |texts| {
                count(texts, POTION) == 2 && count(texts, SKULL) == 0
            })?;

            let day: String = offers::date(1_700_864_000).chars().take(10).collect();
            write(&mut played, SINCE, &day)?;
            played.texts("only the potion of the later day", |texts| {
                count(texts, POTION) == 1 && count(texts, SKULL) == 0
            })?;

            write(&mut played, SINCE, "x")?;
            played.texts("how a day is written", |texts| {
                count(
                    texts,
                    "Write a day as year-month-day, the first one not after the last one.",
                ) == 1
            })?;
        }
        Ok(())
    })
}
