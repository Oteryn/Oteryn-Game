//! A bid on a house of the sorted list, on a real session.
use super::super::houses::Field;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{Live, texts},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
};
use oteryn_client_runtime::{CommandStatus, house};
use oteryn_protocol_oteryn::{
    house::{
        CAPABILITY_HOUSE_V1, COMMAND_TYPE_HOUSE_INTENT, COMMAND_TYPE_HOUSE_QUERY, HouseAction,
        HouseDetails, HouseDisposition, HouseKind, HouseSummary, decode_house_intent,
        encode_house_page, encode_house_result,
    },
    refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        append_command_refusal_detail,
    },
};

const CAPABILITIES: [u32; 3] = [
    CAPABILITY_HOUSE_V1,
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
];
/// The world of the admitted session.
const WORLD: [u8; 16] = [4, 4, 4, 4, 4, 4, 0x70, 4, 0x80, 4, 4, 4, 4, 4, 4, 4];
const WORLD_TEXT: &str = "04040404-0404-7004-8004-040404040404";
const TOWN: &str = "oteryn:content.area.city.thais";
const TOWER: &str = "oteryn:content.house.demon_tower";
const VILLAGE_1: &str = "oteryn:content.house.fibula_village_1";
const VILLAGE_3: &str = "oteryn:content.house.fibula_village_3";
const AUCTIONED: u8 = 2;

fn field(app: &mut App, wanted: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
}

/// The outermost node of the house window.
fn window(app: &mut App) -> Option<Entity> {
    let mut entity = field(app, 0)?;
    let world = app.world();
    while let Some(parent) = world.get::<ChildOf>(entity) {
        entity = parent.parent();
    }
    Some(entity)
}

/// The number and the house of every listed row, from the top.
fn listed(app: &mut App) -> Vec<(String, String)> {
    let Some(root) = window(app) else {
        return Vec::new();
    };
    texts(app.world(), root)
        .lines()
        .filter_map(|line| {
            let (number, rest) = line.split_once(". ")?;
            let (house, _) = rest.split_once(" [")?;
            house
                .starts_with("oteryn:content.house.")
                .then(|| (number.to_owned(), house.to_owned()))
        })
        .collect()
}

/// A house of `content/houses/houses-00000-00499.json` on auction.
fn auction(
    house: &str,
    (name, size, beds, rent): (&str, u32, u16, u64),
    entrance: (u16, u16, i8),
    own_maximum: Option<u64>,
) -> HouseSummary {
    HouseSummary {
        details: Some(HouseDetails {
            name: name.into(),
            size,
            beds,
            entrance,
        }),
        house: house.into(),
        kind: HouseKind::PrivateHouse,
        state: AUCTIONED,
        rent,
        revision: 1,
        acl_revision: 1,
        owned: false,
        move_out_ms: None,
        price: 0,
        ends_ms: Some(1_800_000_000_000),
        own_maximum,
    }
}

/// The rows after the tower: `HouseOwner::query_houses` (`crates/gameplay/dispatch-house`)
/// sends them in the order of their keys.
fn villages(own_maximum: Option<u64>) -> Vec<HouseSummary> {
    vec![
        auction(
            VILLAGE_1,
            ("Fibula Village 1", 13, 1, 25_000),
            (32_176, 32_433, 7),
            own_maximum,
        ),
        auction(
            VILLAGE_3,
            ("Fibula Village 3", 54, 4, 80_000),
            (32_196, 32_438, 7),
            None,
        ),
    ]
}

fn answer(live: &mut Live, id: u64, rows: &[HouseSummary]) -> TestResult {
    let page = encode_house_page(rows, None, false).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &page)
}

/// The house window with the three auctions of the town, sorted by area.
fn sorted(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    let client = &mut live.client;
    client.wait("the houses of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.house_panel().model.selected)
    })?;
    let held = [
        (KeyCode::ControlLeft, Key::Control),
        (KeyCode::ShiftLeft, Key::Shift),
    ];
    for (code, key) in held.clone() {
        client.key(code, key, ButtonState::Pressed)?;
    }
    client.type_text(&[(KeyCode::KeyH, "H")])?;
    for (code, key) in held {
        client.key(code, key, ButtonState::Released)?;
    }
    client.option_type("the world", |app| field(app, 0), WORLD_TEXT)?;
    client.option_type("the town", |app| field(app, 1), TOWN)?;
    client.option_press("Query", |app| button_captioned(app, "Query"))?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    assert_eq!(payload, house::query(WORLD, TOWN, None)?.payload);
    let mut rows = vec![auction(
        TOWER,
        ("Demon Tower", 72, 2, 100_000),
        (32_601, 32_116, 7),
        None,
    )];
    rows.extend(villages(None));
    answer(&mut live, id, &rows)?;
    live.reads(VILLAGE_3, window)?;
    let client = &mut live.client;
    client.option_press("Sort by area", |app| button_captioned(app, "Sort by area"))?;
    // `house.lua`, sort type 2: `a.sqm < b.sqm`.
    client.wait("the houses in the order of their area", |app| {
        let rows = listed(app);
        rows.iter()
            .map(|(_, house)| house.as_str())
            .eq([VILLAGE_1, VILLAGE_3, TOWER])
    })?;
    Ok(live)
}

/// Bids 1000 gold on the first listed house and returns the number of the request.
fn bid_on_the_smallest(live: &mut Live) -> TestResult<u64> {
    let client = &mut live.client;
    let (number, _) = listed(&mut client.app).swap_remove(0);
    client.option_type("the row", |app| field(app, 2), &number)?;
    client.option_type("the bid", |app| field(app, 3), "1000")?;
    client.option_type("the confirmation", |app| field(app, 6), "CONFIRM")?;
    client.option_press("Bid", |app| button_captioned(app, "Bid"))?;
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_INTENT)?;
    let intent = decode_house_intent(&payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (intent.world, intent.house.as_str(), intent.action),
        (WORLD, VILLAGE_1, HouseAction::Bid(1000))
    );
    Ok(id)
}

/// `house.lua`, `bidArea.bid.onClick` and `g_game.requestBidHouse(house.id, value)`: the bid is
/// for the house the player chose, wherever the sorted list shows it.
#[test]
fn a_bid_goes_to_the_house_chosen_in_the_sorted_list() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = sorted(size)?;
            let id = bid_on_the_smallest(&mut live)?;
            // `HouseOwner::house_intent` (`crates/gameplay/dispatch-house`) after `house_bid`.
            let done = encode_house_result(HouseDisposition::Ok, 0);
            live.reply(id, CommandStatus::Accepted, &done)?;
            // The next command reads the auction again: the bid itself was sent once.
            let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
            assert_eq!(payload, house::query(WORLD, TOWN, Some(TOWER))?.payload);
            live.reads("House updated", window)?;
            answer(&mut live, id, &villages(Some(1000)))?;
            live.reads("your maximum bid: 1000", window)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_bid_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = sorted(size)?;
            let id = bid_on_the_smallest(&mut live)?;
            // `rejected` of `dispatch-house` (`house_intent.rs`) for an unfunded bid.
            let mut refused = encode_house_result(HouseDisposition::Rejected, 0);
            append_command_refusal_detail(
                &mut refused,
                &CAPABILITIES,
                RefusalDetail::InsufficientFunds,
            );
            live.reply(id, CommandStatus::Accepted, &refused)?;
            live.reads("You do not have enough funds.", window)?;
            live.client
                .option_press("Query", |app| button_captioned(app, "Query"))?;
            live.request(COMMAND_TYPE_HOUSE_QUERY)?;
        }
        Ok(())
    })
}
