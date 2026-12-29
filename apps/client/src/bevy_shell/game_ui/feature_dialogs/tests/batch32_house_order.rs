//! The orders of the house list: by name in the client, by auction end from the server.
use super::super::houses::Field;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{Live, texts},
    owner::HostOwner,
};
use bevy::prelude::*;
use oteryn_client_runtime::{CommandStatus, house};
use oteryn_protocol_oteryn::house::{
    CAPABILITY_HOUSE_AUCTION_ORDER_V1, CAPABILITY_HOUSE_V1, COMMAND_TYPE_HOUSE_AUCTION_LIST,
    COMMAND_TYPE_HOUSE_QUERY, HouseDetails, HouseDisposition, HouseKind, HouseSummary,
    encode_house_page, encode_house_result,
};

/// The world of the admitted session.
const WORLD: [u8; 16] = [4, 4, 4, 4, 4, 4, 0x70, 4, 0x80, 4, 4, 4, 4, 4, 4, 4];
const WORLD_TEXT: &str = "04040404-0404-7004-8004-040404040404";
const TOWN: &str = "oteryn:content.area.city.thais";
const TOWER: &str = "oteryn:content.house.demon_tower";
const VILLAGE_1: &str = "oteryn:content.house.fibula_village_1";
const VILLAGE_3: &str = "oteryn:content.house.fibula_village_3";
const BY_KEY: [&str; 3] = [TOWER, VILLAGE_1, VILLAGE_3];
const BY_AREA: [&str; 3] = [VILLAGE_1, VILLAGE_3, TOWER];
const BY_END: [&str; 3] = [VILLAGE_3, TOWER, VILLAGE_1];
/// The line above the list that names the server's own order.
const SERVER_ORDER: &str = "Server order: auction end";

fn field(app: &mut App, wanted: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
}

/// All texts of the house window.
fn shown(app: &mut App) -> String {
    let Some(mut root) = field(app, 0) else {
        return String::new();
    };
    let world = app.world();
    while let Some(parent) = world.get::<ChildOf>(root) {
        root = parent.parent();
    }
    texts(world, root)
}

/// The listed houses, from the top.
fn listed(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once(". ")?;
            let (house, _) = rest.split_once(" [")?;
            house.starts_with("oteryn:content.house.").then_some(house)
        })
        .collect()
}

/// A house of `content/houses/houses-00000-00499.json` whose auction ends on this day.
fn auction(house: &str) -> HouseSummary {
    let (name, size, beds, rent, entrance, day) = match house {
        TOWER => ("Demon Tower", 72, 2, 100_000, (32_601, 32_116, 7), 2),
        VILLAGE_1 => ("Fibula Village 1", 13, 1, 25_000, (32_176, 32_433, 7), 3),
        _ => ("Fibula Village 3", 54, 4, 80_000, (32_196, 32_438, 7), 1),
    };
    HouseSummary {
        details: Some(HouseDetails {
            name: name.into(),
            size,
            beds,
            entrance,
        }),
        house: house.into(),
        kind: HouseKind::PrivateHouse,
        state: 2,
        rent,
        revision: 1,
        acl_revision: 1,
        owned: false,
        move_out_ms: None,
        price: 0,
        ends_ms: Some(1_800_000_000_000 + day * 86_400_000),
        own_maximum: None,
    }
}

/// `HouseOwner::query_houses` (`crates/gameplay/dispatch-house`) answers 57 by key and 6390 by
/// the end of the auctions.
fn page(houses: [&str; 3]) -> TestResult<Vec<u8>> {
    encode_house_page(&houses.map(auction), None, false)
        .map_err(|error| format!("{error:?}").into())
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    let find = |app: &mut App| button_captioned(app, caption);
    live.client.option_press(caption, find)
}

/// Waits until the window lists the houses in this order, by the server's order or not.
fn reads(live: &mut Live, what: &str, houses: [&str; 3], server_order: bool) -> TestResult {
    let mut last = String::new();
    live.client
        .wait(what, |app| {
            last = shown(app);
            listed(&last) == houses && last.contains(SERVER_ORDER) == server_order
        })
        .map_err(|error| format!("{error}; the window shows\n{last}").into())
}

/// The server's refusal of a list, as `HouseOwner::query_houses` sends it to a player without
/// control of the character.
fn refuse(live: &mut Live, id: u64) -> TestResult {
    let refused = encode_house_result(HouseDisposition::Rejected, 0);
    live.reply(id, CommandStatus::Accepted, &refused)?;
    live.client.wait("the refusal", |app| {
        shown(app).contains("Server refused catalogue")
    })
}

fn opened(size: [u32; 2]) -> TestResult<Live> {
    let capabilities = [CAPABILITY_HOUSE_V1, CAPABILITY_HOUSE_AUCTION_ORDER_V1];
    let mut live = Live::new(size, &capabilities, &[])?;
    let client = &mut live.client;
    client.wait("the houses of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.house_panel().model.selected)
    })?;
    // The Houses button of the toolbar does this (`ui/toolbar/shortcuts.rs`); no key opens it.
    client
        .app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .request_toolbar_house();
    client.option_type("the world", |app| field(app, 0), WORLD_TEXT)?;
    client.option_type("the town", |app| field(app, 1), TOWN)?;
    Ok(live)
}

/// `house.lua`, `Cyclopedia.SortList` and `Cyclopedia.houseSort`. Its orders by rent and by bid
/// have no button here.
#[test]
fn the_house_list_follows_the_order_the_player_clicked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            // After a refusal the session goes on and the player can ask again.
            press(&mut live, "Query")?;
            let (id, asked) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
            assert_eq!(asked, house::query(WORLD, TOWN, None)?.payload);
            refuse(&mut live, id)?;
            press(&mut live, "Query")?;
            let (id, asked) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
            assert_eq!(asked, house::query(WORLD, TOWN, None)?.payload);
            live.reply(id, CommandStatus::Accepted, &page(BY_KEY)?)?;
            reads(&mut live, "the catalogue", BY_KEY, false)?;

            // A refused order leaves the list of before.
            let by_end = house::auction_query(WORLD, TOWN, None)?.payload;
            press(&mut live, "Sort by auction end")?;
            let (id, asked) = live.request(COMMAND_TYPE_HOUSE_AUCTION_LIST)?;
            assert_eq!(asked, by_end);
            refuse(&mut live, id)?;
            reads(&mut live, "the kept catalogue", BY_KEY, false)?;

            press(&mut live, "Sort by area")?;
            reads(&mut live, "the order by area", BY_AREA, false)?;
            // The next command is 6390: the order by area was made in the client.
            press(&mut live, "Sort by auction end")?;
            let (id, asked) = live.request(COMMAND_TYPE_HOUSE_AUCTION_LIST)?;
            assert_eq!(asked, by_end);
            live.reply(id, CommandStatus::Accepted, &page(BY_END)?)?;
            reads(&mut live, "the order by auction end", BY_END, true)?;

            // `house.lua`, sort type 1: `a.name < b.name`.
            press(&mut live, "Sort by name")?;
            reads(&mut live, "the order by name", BY_KEY, true)?;
            press(&mut live, "Catalogue order")?;
            let (id, asked) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
            assert_eq!(asked, house::query(WORLD, TOWN, None)?.payload);
            live.reply(id, CommandStatus::Accepted, &page(BY_KEY)?)?;
            reads(&mut live, "the catalogue again", BY_KEY, false)?;
        }
        Ok(())
    })
}
