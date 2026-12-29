//! The market window opened, typed into and clicked over a real session.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    market::{
        self, CAPABILITY_MARKET_V1, COMMAND_TYPE_MARKET, MarketReply, MarketRequest, MarketRow,
    },
    market_details::{
        COMMAND_TYPE_MARKET_DETAILS, Filter, Query, Reply, Statistics, encode_query, encode_reply,
    },
};

const AXE: u32 = 3269;
const GIANT_SWORD: u32 = 3281;
const FIRE_SWORD: u32 = 3280;

fn ware(definition: u32, name: &str, category: &str, level: u16) -> Ware {
    Ware {
        definition,
        name: name.into(),
        categories: vec![category.into()],
        vocations: None,
        level: Some(level),
        forge_class: None,
        depot_units: 3,
        appearance: None,
    }
}

/// `dispatch-market`, `market/details.rs`, projects this page and the names of all categories.
fn wares(items: Vec<Ware>) -> Reply {
    Reply::Catalogue {
        items,
        categories: vec!["Axes".into(), "Swords".into()],
        page: 0,
        has_next: false,
    }
}

fn catalogue(filter: Filter) -> Query {
    Query::Catalogue { filter, page: 0 }
}

/// The client's next request is this query, answered with this reply.
fn answers(live: &mut Live, what: &str, query: &Query, reply: &Reply) -> TestResult {
    let payload = encode_query(query).map_err(|error| format!("{error:?}"))?;
    let id = live.asks_for(what, COMMAND_TYPE_MARKET_DETAILS, &payload)?;
    let reply = encode_reply(reply).map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &reply)
}

/// The window opens with the first page of the whole catalogue.
fn open(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::opened_by(size, "shell.market", &[CAPABILITY_MARKET_V1], &[])?;
    answers(
        &mut live,
        "the catalogue",
        &catalogue(Filter::default()),
        &wares(vec![
            ware(AXE, "Battle Axe", "Axes", 0),
            ware(GIANT_SWORD, "Giant Sword", "Swords", 55),
        ]),
    )?;
    live.shows("Battle Axe")?;
    Ok(live)
}

fn offer(number: u8, definition: u32, side: u8, amount: u32, price: u64, state: u8) -> MarketRow {
    let mut offer = [number; 16];
    // The server numbers its offers with UUIDs of version 7.
    (offer[6], offer[8]) = (0x70, 0x80);
    MarketRow {
        offer,
        definition,
        side,
        amount,
        price,
        state,
        anonymous: false,
    }
}

fn search(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<Search>>()
        .iter(world)
        .next()
}

fn action(app: &mut App, wanted: fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.kind).then_some(entity))
}

#[test]
fn a_typed_name_finds_the_ware_whose_own_book_opens() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            live.client
                .option_type("the search field", search, "sword")?;
            live.client.click("Search", |app| {
                action(app, |kind| matches!(kind, Kind::Search))
            })?;
            let filter = Filter {
                search: "sword".into(),
                ..Filter::default()
            };
            answers(
                &mut live,
                "the search",
                &catalogue(filter),
                &wares(vec![
                    ware(GIANT_SWORD, "Giant Sword", "Swords", 55),
                    ware(FIRE_SWORD, "Fire Sword", "Swords", 30),
                ]),
            )?;
            live.shows("Fire Sword")?;
            assert!(!live.says("Battle Axe"), "a ware of the old page stays");

            live.client
                .click_scrolled("Fire Sword", |app| button_captioned(app, "Fire Sword"))?;
            answers(
                &mut live,
                "the book of the clicked ware",
                &Query::Book {
                    definition: FIRE_SWORD,
                    page: 0,
                },
                &Reply::Book {
                    definition: FIRE_SWORD,
                    page: 0,
                    rows: vec![
                        offer(1, FIRE_SWORD, 2, 7, 4011, 1),
                        offer(2, FIRE_SWORD, 1, 9, 3503, 1),
                    ],
                    statistics: Statistics {
                        definition: FIRE_SWORD,
                        as_of_us: 2_592_000_000_000,
                        ..Statistics::default()
                    },
                    has_next: false,
                },
            )?;
            // Amount times the piece price of the sell and of the buy offer.
            live.shows("28077")?;
            live.shows("31527")?;
            live.shows("In depot: 3")?;

            live.client
                .click_scrolled("Giant Sword", |app| button_captioned(app, "Giant Sword"))?;
            // The server answers so while it still writes this order book.
            answers(
                &mut live,
                "the other book",
                &Query::Book {
                    definition: GIANT_SWORD,
                    page: 0,
                },
                &Reply::Refused { code: 15 },
            )?;
            live.shows("Market refused: order book busy")?;
        }
        Ok(())
    })
}

#[test]
fn level_depot_and_category_filters_reach_the_server_together() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0])?;
        live.client.option_type(
            "the minimum level",
            |app| named(app, "market.filter.minimum"),
            "50",
        )?;
        for name in ["market.filter.depot", "market.filter.apply"] {
            live.client.click_scrolled(name, |app| named(app, name))?;
        }
        let mut filter = Filter {
            minimum_level: Some(50),
            depot_only: true,
            ..Filter::default()
        };
        answers(
            &mut live,
            "the filters",
            &catalogue(filter.clone()),
            &wares(vec![ware(GIANT_SWORD, "Giant Sword", "Swords", 55)]),
        )?;
        live.shows("Giant Sword")?;
        assert!(!live.says("Battle Axe"), "a ware of the old page stays");

        live.client
            .click_scrolled("Axes", |app| button_captioned(app, "Axes"))?;
        filter.category = Some("Axes".into());
        // `market.rs` of the same server refuses with 9 when it cannot prove the Character.
        answers(
            &mut live,
            "the category",
            &catalogue(filter),
            &Reply::Refused { code: 9 },
        )?;
        live.shows("Market metadata is unavailable")?;
        live.shows("No catalogue items loaded")
    })
}

/// The next command is this action on this page or offer; returns its number.
fn asks(live: &mut Live, action: u8, page: u32, offer: [u8; 16]) -> TestResult<u64> {
    let request = MarketRequest {
        action,
        definition: 0,
        offer,
        amount: 0,
        price: 0,
        anonymous: false,
        page,
    };
    let payload = market::encode_request(request).map_err(|error| format!("{error:?}"))?;
    live.asks_for(&format!("{request:?}"), COMMAND_TYPE_MARKET, &payload)
}

/// The frame of `dispatch-market`, `market.rs`: a list, a settled change or `refused`.
fn reply((action, code): (u8, u8), offer: [u8; 16], rows: Vec<MarketRow>) -> TestResult<Vec<u8>> {
    let reply = MarketReply {
        action,
        code,
        offer,
        rows,
    };
    Ok(market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?)
}

#[test]
fn own_offers_and_history_show_every_row_of_the_asked_page() -> TestResult {
    scenario(|| {
        let none = [0; 16];
        for size in SIZES {
            let mut live = open(size)?;
            live.client
                .click("My Offers", |app| named(app, "market.tab.own"))?;
            let id = asks(&mut live, 3, 0, none)?;
            // A page of the server holds 32 offers.
            let first: Vec<_> = (1..=32_u8)
                .map(|n| offer(n, FIRE_SWORD, 2, u32::from(n), 4000, 1))
                .collect();
            live.server.accept(id, &reply((3, 1), none, first)?)?;
            live.shows("Page 1")?;
            for n in 1..=32 {
                let total = n * 4000;
                live.shows(&format!(
                    "Item 3280 · sell · amount {n} · price 4000 · total {total} · state 1"
                ))?;
            }

            live.client.click_scrolled("Next", |app| {
                action(app, |kind| matches!(kind, Kind::Intent(Intent::NextPage)))
            })?;
            let id = asks(&mut live, 3, 1, none)?;
            let last = vec![
                offer(40, GIANT_SWORD, 1, 5, 17000, 1),
                offer(41, AXE, 2, 8, 90, 1),
            ];
            live.server.accept(id, &reply((3, 1), none, last)?)?;
            live.shows("Page 2")?;
            live.shows("Item 3281 · buy · amount 5 · price 17000 · total 85000 · state 1")?;
            live.shows("Item 3269 · sell · amount 8 · price 90 · total 720 · state 1")?;
            assert!(!live.says("price 4000"), "an offer of the first page stays");

            // The second offer of the page is cancelled, once in vain.
            live.client.click_scrolled("the second offer", |app| {
                named(app, "market.offer.select.1")
            })?;
            let cancelled = offer(41, AXE, 2, 8, 90, 1).offer;
            for refused in [true, false] {
                live.client.click_scrolled("Cancel selected offer", |app| {
                    named(app, "market.offer.cancel")
                })?;
                let id = asks(&mut live, 7, 0, cancelled)?;
                if refused {
                    live.server.accept(id, &reply((0, 6), none, Vec::new())?)?;
                    live.shows("Market refused: offer is no longer available")?;
                    live.shows("Item 3269 · sell · amount 8 · price 90 · total 720 · state 1")?;
                } else {
                    live.server
                        .accept(id, &reply((7, 1), cancelled, Vec::new())?)?;
                }
            }
            // A settled change reads the page again.
            let id = asks(&mut live, 3, 1, none)?;
            let left = vec![offer(40, GIANT_SWORD, 1, 5, 17000, 1)];
            live.server.accept(id, &reply((3, 1), none, left)?)?;
            live.shows("Item 3281 · buy")?;
            live.client.wait("the cancelled offer is gone", |app| {
                named(app, "market.offer.select.0").is_some()
                    && named(app, "market.offer.select.1").is_none()
            })?;

            live.client
                .click("Offer History", |app| named(app, "market.tab.history"))?;
            let id = asks(&mut live, 4, 0, none)?;
            let ended = vec![
                offer(41, AXE, 2, 8, 90, 2),
                offer(50, FIRE_SWORD, 1, 6, 3900, 2),
            ];
            live.server.accept(id, &reply((4, 1), none, ended)?)?;
            live.shows("Item 3269 · sell · amount 8 · price 90 · total 720 · state 2")?;
            live.shows("Item 3280 · buy · amount 6 · price 3900 · total 23400 · state 2")?;
            assert!(!live.says("Item 3281"), "an own offer stays in the history");
        }
        Ok(())
    })
}
