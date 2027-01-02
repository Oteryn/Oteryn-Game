//! The purchase history opened by its key: the next page is asked for with the server's cursor,
//! a refusal keeps the shown page, and the rows of two pages do not mix.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::*;
use oteryn_client_runtime::discovery::store::{
    StoreHistoryEntry, StoreHistoryPage, StoreHistoryRequest, encode_history_page,
    encode_purchase_history_request,
};

/// The Store and its purchase history.
const CAPABILITIES: [u32; 2] = [154, 285];
const COMMAND: u32 = 501;
/// The time and the number of the last purchase of a page, as `format_history_cursor` has it.
const CURSOR: &str = "1700000000000.20202020202070208020202020202020";
const POTION: &str = "Health Potion 125";
const SKULL: &str = "Mount Corpsefire Skull";

fn purchase(number: u8, offer: &str, price: u64) -> StoreHistoryEntry {
    let mut order_id = [number; 16];
    order_id[6] = 0x70;
    order_id[8] = 0x80;
    StoreHistoryEntry {
        order_id,
        offer_key: offer.into(),
        catalog_revision: "1".into(),
        price,
        currency: "TIBIA_COIN".into(),
        purchased_at_unix_ms: 1_700_000_000_000,
    }
}

fn request(cursor: &str) -> TestResult<Vec<u8>> {
    let request = StoreHistoryRequest {
        page_cursor: cursor.into(),
    };
    encode_purchase_history_request(&request).map_err(|error| fault(error).into())
}

/// `dispatch-store`, `gameplay_transport/store.rs`, sends 32 purchases and a cursor while there
/// are more. Without refusal details it refuses with an empty reply; the first next page fails so.
fn serve(kind: u32, payload: &[u8], refused: &mut bool) -> Result<Answer, String> {
    if kind != COMMAND {
        return Ok(Answer::reject(Vec::new()));
    }
    let first = request("").map_err(|error| error.to_string())?;
    let next = request(CURSOR).map_err(|error| error.to_string())?;
    let page = if payload == first {
        StoreHistoryPage {
            total_pages: None,
            entries: (1..=32)
                .map(|number| purchase(number, "store:health-potion-125", 6))
                .collect(),
            next_page_cursor: CURSOR.into(),
        }
    } else if payload != next {
        return Err(format!("no such page: {payload:?}"));
    } else if std::mem::replace(refused, true) {
        StoreHistoryPage {
            total_pages: None,
            entries: vec![purchase(33, "store:mount:corpsefire-skull", 750)],
            next_page_cursor: String::new(),
        }
    } else {
        return Ok(Answer::reject(Vec::new()));
    };
    encode_history_page(&page)
        .map(Answer::accept)
        .map_err(fault)
}

/// The purchases scroll in their own area inside the Store's page: the wheel turns over them.
fn next_page(played: &mut Played) -> TestResult {
    let find = |app: &mut App| button_captioned(app, "Next Page");
    played.client.click_scrolled("Next Page", find)
}

#[test]
fn the_next_page_of_the_history_follows_the_cursor_of_the_server() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, payload| {
                serve(kind, payload, &mut refused)
            })?;
            played.client.wait("the history of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.discovery_panel().history.selected)
            })?;
            played.client.press_chord("Ctrl+Alt+H")?;
            assert_eq!(played.sent(COMMAND)?, request("")?);
            played.texts("the first page", |texts| {
                [
                    "Date",
                    "Balance",
                    "Description",
                    &*crate::bevy_shell::game_ui::store::offers::date(1_700_000_000),
                    "-6",
                    "Page 1",
                ]
                .iter()
                .all(|part| texts.iter().any(|text| text == part))
                    && texts.iter().filter(|text| *text == POTION).count() == 32
            })?;

            next_page(&mut played)?;
            assert_eq!(played.sent(COMMAND)?, request(CURSOR)?);
            played.texts("the refusal above the same page", |texts| {
                texts
                    .iter()
                    .any(|text| text.contains("Purchase history refused"))
                    && texts.iter().any(|text| text == POTION)
            })?;

            next_page(&mut played)?;
            assert_eq!(played.sent(COMMAND)?, request(CURSOR)?);
            played.texts("only the second page", |texts| {
                ["-750", SKULL, "Page 2/2"]
                    .iter()
                    .all(|part| texts.iter().any(|text| text == part))
                    && !texts.iter().any(|text| text == POTION)
            })?;

            // The way back needs no request: the page is still here.
            played
                .client
                .click_scrolled("Prev Page", |app| button_captioned(app, "Prev Page"))?;
            played.texts("the first page again", |texts| {
                texts.iter().any(|text| text == "Page 1/2")
                    && texts.iter().filter(|text| *text == POTION).count() == 32
            })?;
            assert!(played.unread(COMMAND).is_empty());
        }
        Ok(())
    })
}
