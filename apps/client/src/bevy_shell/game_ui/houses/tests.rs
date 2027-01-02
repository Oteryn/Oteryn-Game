//! The Houses tab driven by the player's pointer and keys on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::{
        live_client_tests::{Live, texts},
        parts::{Cell, Combo},
    },
};
use bevy::ui::InteractionDisabled;
use oteryn_client_runtime::CommandStatus;
use oteryn_protocol_oteryn::{
    house::{
        CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1, CAPABILITY_HOUSE_GUILD_ACL_V1, CAPABILITY_HOUSE_V1,
        COMMAND_TYPE_HOUSE_QUERY, HouseDetails, HouseKind, HouseSummary, encode_house_page,
    },
    house_sale::{
        COMMAND, HouseSaleReply, HouseSaleRequest, HouseSaleRow, encode_reply, encode_request,
    },
    refusal_detail::{CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1},
};

#[path = "tests/access.rs"]
mod access;
#[path = "tests/browse.rs"]
mod browse;
#[path = "tests/link.rs"]
mod link;
#[path = "tests/picture.rs"]
mod picture;
#[path = "tests/sale.rs"]
mod sale;
#[path = "tests/spell.rs"]
mod spell;

const CAPABILITIES: [u32; 5] = [
    CAPABILITY_HOUSE_V1,
    CAPABILITY_HOUSE_GUILD_ACL_V1,
    CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1,
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
];
/// The world of the admitted session.
const WORLD: [u8; 16] = [4, 4, 4, 4, 4, 4, 0x70, 4, 0x80, 4, 4, 4, 4, 4, 4, 4];
const WORLD_TEXT: &str = "04040404-0404-7004-8004-040404040404";
const THAIS: &str = "oteryn:content.area.city.thais";
const TOWER: &str = "oteryn:content.house.demon_tower";
const VILLAGE_1: &str = "oteryn:content.house.fibula_village_1";
const VILLAGE_3: &str = "oteryn:content.house.fibula_village_3";
const HOUR: i64 = 3_600_000;
/// 2027-01-15 08:00 UTC.
const NOW: i64 = 1_800_000_000_000;
const TOWNS: &str = "cyclopedia.houses.town";
const ORDER: &str = "cyclopedia.houses.sort";
const STATE: &str = "cyclopedia.houses.state";
const NOTICE: &str = "cyclopedia.houses.notice";
const WINDOW: &str = "cyclopedia.window";

fn window(app: &mut App) -> Option<Entity> {
    named(app, WINDOW)
}
fn reads(app: &mut App, name: &str) -> String {
    named(app, name)
        .and_then(|entity| app.world().get::<Text>(entity))
        .map(|text| text.0.clone())
        .unwrap_or_default()
}
/// Waits for the line below the list.
fn noticed(live: &mut Live, text: &str) -> TestResult {
    live.reads(text, |app| named(app, NOTICE))
}
fn act(app: &mut App, act: Act) -> Option<Entity> {
    named(app, &format!("cyclopedia.houses.{act:?}"))
}
fn press(live: &mut Live, wanted: Act) -> TestResult {
    live.client
        .option_press(&format!("{wanted:?}"), |app| act(app, wanted))
}
fn is_disabled(app: &mut App, wanted: Act) -> bool {
    act(app, wanted).is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_some())
}
fn typed(live: &mut Live, name: &str, text: &str) -> TestResult {
    live.client.option_type(name, |app| named(app, name), text)
}
/// Chooses an entry of a combo box by its text.
fn pick(live: &mut Live, combo: &str, option: &str) -> TestResult {
    let client = &mut live.client;
    client.wait(option, |app| {
        named(app, combo)
            .and_then(|entity| app.world().get::<Combo>(entity))
            .is_some_and(|combo| combo.options.iter().any(|found| found == option))
    })?;
    client.option_press(combo, |app| named(app, combo))?;
    client.option_press(option, |app| {
        let menu = named(app, "Combo box menu")?;
        let world = app.world();
        let frame = *world.get::<Children>(menu)?.first()?;
        let entries = *world.get::<Children>(frame)?.first()?;
        world.get::<Children>(entries)?.iter().find(|entry| {
            world.get::<Children>(*entry).is_some_and(|texts| {
                texts
                    .iter()
                    .any(|text| world.get::<Text>(text).is_some_and(|text| text.0 == option))
            })
        })
    })
}
fn chosen(app: &mut App, combo: &str) -> String {
    named(app, combo)
        .and_then(|entity| app.world().get::<Combo>(entity))
        .and_then(|combo| combo.options.get(combo.selected).cloned())
        .unwrap_or_default()
}
/// The uppermost text of a line of the list.
fn heading(world: &World, entity: Entity) -> Option<String> {
    if let Some(text) = world.get::<Text>(entity) {
        return Some(text.0.clone());
    }
    world
        .get::<Children>(entity)?
        .iter()
        .find_map(|child| heading(world, child))
}
/// The lines of the list on the screen, from the top.
fn cells(app: &mut App) -> Vec<(String, Entity)> {
    let world = app.world_mut();
    let mut cells: Vec<_> = world
        .query::<(Entity, &Cell, &InheritedVisibility)>()
        .iter(world)
        .filter_map(|(entity, cell, shown)| Some((cell.index().filter(|_| shown.get())?, entity)))
        .collect();
    cells.sort_unstable();
    cells
        .into_iter()
        .filter_map(|(_, entity)| Some((heading(app.world(), entity)?, entity)))
        .collect()
}
fn listed(app: &mut App) -> Vec<String> {
    cells(app).into_iter().map(|cell| cell.0).collect()
}
fn line(app: &mut App, name: &str) -> Option<Entity> {
    cells(app)
        .into_iter()
        .find_map(|(found, entity)| (found == name).then_some(entity))
}
/// Waits until the list names exactly these lines in this order.
fn lists(live: &mut Live, names: &[&str]) -> TestResult {
    let mut last = Vec::new();
    live.client
        .wait("the houses in their order", |app| {
            last = listed(app);
            last == names
        })
        .map_err(|error| format!("{error}: wanted {names:?}, the list has {last:?}").into())
}
fn choose(live: &mut Live, name: &str) -> TestResult {
    live.client.option_press(name, |app| line(app, name))?;
    settle(live);
    Ok(())
}
/// Lets the tab draw what a click changed.
fn settle(live: &mut Live) {
    for _ in 0..4 {
        live.client.app.update();
    }
}
/// Reads the question and answers it.
fn answer(live: &mut Live, question: &str, yes: bool) -> TestResult {
    live.reads(question, |app| named(app, "Question"))?;
    let word = if yes { "Yes" } else { "No" };
    live.client
        .option_press(word, |app| button_captioned(app, word))?;
    live.client.wait("the question closed", |app| {
        named(app, "Question").is_none()
    })?;
    settle(live);
    Ok(())
}

/// The house of the player. Names and rents: `content/houses/houses-00000-00499.json`; `allowed`
/// here and below: `game_house_sale_projection` (migration 2604).
fn own(revision: u64) -> HouseSaleRow {
    HouseSaleRow {
        house: VILLAGE_3.into(),
        name: "Fibula Village 3".into(),
        revision,
        owner: "Tomas Reed".into(),
        recipient: String::new(),
        transfer_state: 0,
        due_at_unix_ms: 0,
        price: 0,
        rent: 80_000,
        allowed: 10,
        move_out_state: 0,
    }
}
/// The next command is this one; `Live::request` takes the commands in their order.
fn sale(live: &mut Live, wanted: &HouseSaleRequest) -> TestResult<u64> {
    let (id, payload) = live.request(COMMAND)?;
    let bytes = encode_request(wanted).map_err(|error| format!("{error:?}"))?;
    assert_eq!(payload, bytes, "wanted {wanted:?}");
    Ok(id)
}
/// Answers as `house_sale_wire` (`crates/gameplay/dispatch-house`) does: every accepted action
/// returns the fresh list in the order of the house keys.
fn own_houses(live: &mut Live, id: u64, rows: Vec<HouseSaleRow>, has_more: bool) -> TestResult {
    let reply = encode_reply(&HouseSaleReply {
        now_unix_ms: NOW,
        rows,
        has_more,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &reply)?;
    live.client.wait("the answer to the house command", |app| {
        Live::play(app).is_some_and(|play| !play.link.house_ownership_panel().model.pending())
    })
}

/// A house of `content/houses/houses-00000-00499.json` on auction, with a bid.
fn auction(house: &str) -> HouseSummary {
    let (name, size, beds, rent, entrance, days) = match house {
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
        price: 1_500,
        ends_ms: u64::try_from(NOW + days * 24 * HOUR).ok(),
        own_maximum: None,
    }
}
fn rented(house: &str, owned: bool) -> HouseSummary {
    HouseSummary {
        state: 3,
        price: 0,
        ends_ms: None,
        owned,
        acl_revision: 4,
        ..auction(house)
    }
}
/// Answers the question for the houses of Thais.
fn town(live: &mut Live, rows: &[HouseSummary]) -> TestResult {
    let (id, payload) = live.request(COMMAND_TYPE_HOUSE_QUERY)?;
    let wanted = oteryn_client_runtime::house::query(WORLD, THAIS, None)?;
    assert_eq!(payload, wanted.payload);
    page(live, id, rows)
}
fn page(live: &mut Live, id: u64, rows: &[HouseSummary]) -> TestResult {
    let page = encode_house_page(rows, None, true).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &page)?;
    live.client.wait("the houses of the town", |app| {
        Live::play(app).is_some_and(|play| {
            let model = play.link.house_panel().model;
            model.pending.is_none() && !model.collecting
        })
    })?;
    settle(live);
    Ok(())
}

/// The session with the houses, before the tab opens.
fn admitted(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    live.client.wait("the houses of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.house_panel().model.selected)
    })?;
    live.client.link()?.house_world(WORLD_TEXT);
    Ok(live)
}
/// The Houses button of the toolbar does this (`ui/toolbar/shortcuts.rs`); no key opens it.
fn open(live: &mut Live) {
    live.client
        .app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .request_toolbar_house();
}
/// The open tab; it asks for the player's own houses first and gets these.
fn opened(size: [u32; 2], rows: Vec<HouseSaleRow>) -> TestResult<Live> {
    let mut live = admitted(size)?;
    open(&mut live);
    let id = sale(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
    own_houses(&mut live, id, rows, false)?;
    settle(&mut live);
    Ok(live)
}
/// The tab with these houses of Thais.
fn thais(size: [u32; 2], rows: &[HouseSummary]) -> TestResult<Live> {
    let mut live = opened(size, Vec::new())?;
    pick(&mut live, TOWNS, "Thais")?;
    town(&mut live, rows)?;
    Ok(live)
}
/// Asks for Thais again, over the player's own houses: the box is silent for the chosen town.
fn reloaded(live: &mut Live, rows: &[HouseSummary]) -> TestResult {
    pick(live, TOWNS, "Own Houses")?;
    let id = sale(live, &HouseSaleRequest::catalogue(String::new()))?;
    own_houses(live, id, Vec::new(), false)?;
    pick(live, TOWNS, "Thais")?;
    town(live, rows)
}
