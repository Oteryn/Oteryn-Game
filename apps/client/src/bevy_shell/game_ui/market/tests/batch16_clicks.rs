//! The market window opened, typed into and clicked over a real session.
use super::super::*;
use super::{hovers, list_row};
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
        COMMAND_TYPE_MARKET_DETAILS, Filter, Query, Reply, Statistics, decode_query, encode_query,
        encode_reply,
    },
};

const AXE: u32 = 3269;
const GIANT_SWORD: u32 = 3281;
const FIRE_SWORD: u32 = 3280;

pub(super) fn ware(definition: u32, name: &str, category: &str, level: u16) -> Ware {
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
pub(super) fn answers(live: &mut Live, what: &str, query: &Query, reply: &Reply) -> TestResult {
    let payload = encode_query(query).map_err(|error| format!("{error:?}"))?;
    let id = live.asks_for(what, COMMAND_TYPE_MARKET_DETAILS, &payload)?;
    let reply = encode_reply(reply).map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &reply)
}

/// The window opens with the first page of the whole catalogue.
pub(super) fn open(size: [u32; 2]) -> TestResult<Live> {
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
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    }
}

fn search(app: &mut App) -> Option<Entity> {
    named(app, "market.search")
}

/// The search starts by itself once the typing rests. A slow machine can rest between two
/// letters, so shorter beginnings of the word may be asked for first.
fn searched(live: &mut Live, word: &str, reply: &Reply) -> TestResult {
    let reply = encode_reply(reply).map_err(|error| format!("{error:?}"))?;
    loop {
        let (id, payload) = live.request(COMMAND_TYPE_MARKET_DETAILS)?;
        let query = decode_query(&payload).map_err(|error| format!("{error:?}"))?;
        let Query::Catalogue { filter, page: 0 } = query else {
            return Err(format!("{query:?} instead of the search").into());
        };
        live.server.accept(id, &reply)?;
        if filter.search == word {
            assert_eq!(
                filter,
                Filter {
                    search: word.into(),
                    ..Filter::default()
                }
            );
            return Ok(());
        }
        assert!(word.starts_with(&filter.search), "{:?}", filter.search);
    }
}

#[test]
fn a_typed_name_finds_the_ware_whose_own_book_opens() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            live.client
                .option_type("the search field", search, "sword")?;
            searched(
                &mut live,
                "sword",
                &wares(vec![
                    ware(GIANT_SWORD, "Giant Sword", "Swords", 55),
                    ware(FIRE_SWORD, "Fire Sword", "Swords", 30),
                ]),
            )?;
            live.shows("Fire Sword")?;
            assert!(!live.says("Battle Axe"), "a ware of the old page stays");

            live.client
                .click_scrolled("Fire Sword", |app| list_row(app, "market.items", 1))?;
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
            live.shows("28,077")?;
            live.shows("31,527")?;
            assert!(hovers(&mut live.client.app, "3x Fire Sword"));

            live.client
                .click_scrolled("Giant Sword", |app| list_row(app, "market.items", 0))?;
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

            live.client.click("the X beside the search", |app| {
                named(app, "market.search.clear")
            })?;
            answers(
                &mut live,
                "the whole catalogue",
                &catalogue(Filter::default()),
                &wares(vec![ware(AXE, "Battle Axe", "Axes", 0)]),
            )?;
            live.shows("Battle Axe")?;
            live.client
                .click("Close", |app| named(app, "market.close"))?;
            live.client.wait("the closed window", |app| {
                named(app, "market.window").is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn locker_class_and_category_filters_reach_the_server_at_once() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0])?;
        let mut filter = Filter {
            depot_only: true,
            ..Filter::default()
        };
        live.client
            .click_scrolled("Show Locker only", |app| named(app, "market.filter.depot"))?;
        answers(
            &mut live,
            "the locker filter",
            &catalogue(filter.clone()),
            &wares(vec![ware(GIANT_SWORD, "Giant Sword", "Swords", 55)]),
        )?;
        live.client.wait("the filtered items", |app| {
            list_row(app, "market.items", 0).is_some() && list_row(app, "market.items", 1).is_none()
        })?;
        assert!(!live.says("Battle Axe"), "a ware of the old page stays");

        live.client
            .click_scrolled("the class box", |app| named(app, "market.filter.class"))?;
        live.client
            .click("Class 3", |app| button_captioned(app, "Class 3"))?;
        filter.forge_class = Some(3);
        answers(
            &mut live,
            "both filters",
            &catalogue(filter.clone()),
            &wares(vec![ware(GIANT_SWORD, "Giant Sword", "Swords", 55)]),
        )?;
        live.client.wait("the answer", |app| {
            list_row(app, "market.items", 0).is_some()
        })?;

        // Another category starts without a class, as in OTClient; the locker filter stays.
        live.client
            .click_scrolled("Axes", |app| list_row(app, "market.categories", 1))?;
        filter.category = Some("Axes".into());
        filter.forge_class = None;
        // `market.rs` of the same server refuses with 9 when it cannot prove the Character.
        answers(
            &mut live,
            "the category",
            &catalogue(filter),
            &Reply::Refused { code: 9 },
        )?;
        live.shows("Market metadata is unavailable")?;
        live.shows("No items found")
    })
}

#[test]
fn a_category_without_classes_switches_the_class_box_off() -> TestResult {
    scenario(|| {
        let mut live = Live::opened_by(SIZES[0], "shell.market", &[CAPABILITY_MARKET_V1], &[])?;
        let page = |ware| Reply::Catalogue {
            items: vec![ware],
            categories: vec!["Axes".into(), "Rings".into()],
            page: 0,
            has_next: false,
        };
        let axe = || page(ware(AXE, "Battle Axe", "Axes", 0));
        answers(
            &mut live,
            "the catalogue",
            &catalogue(Filter::default()),
            &axe(),
        )?;
        live.shows("Battle Axe")?;
        let off = |app: &mut App| {
            named(app, "market.filter.class").is_some_and(|entity| {
                app.world()
                    .get::<bevy::ui::InteractionDisabled>(entity)
                    .is_some()
            })
        };
        assert!(!off(&mut live.client.app), "every category");
        // "Rings" stands before "Weapons: Axes".
        for (row, category, reply, plain) in [
            (
                1,
                "Rings",
                page(ware(FIRE_SWORD, "Life Ring", "Rings", 0)),
                true,
            ),
            (2, "Axes", axe(), false),
        ] {
            live.client
                .click_scrolled(category, |app| list_row(app, "market.categories", row))?;
            let filter = Filter {
                category: Some(category.into()),
                ..Filter::default()
            };
            answers(&mut live, category, &catalogue(filter), &reply)?;
            live.client
                .wait("the class box of the category", |app| off(app) == plain)?;
        }
        Ok(())
    })
}

/// The next command is this action on this page or offer; returns its number.
pub(super) fn asks(live: &mut Live, action: u8, page: u32, offer: [u8; 16]) -> TestResult<u64> {
    let request = MarketRequest {
        action,
        definition: 0,
        offer,
        amount: 0,
        price: 0,
        anonymous: false,
        page,
    };
    let payload =
        market::encode_presented_request(request).map_err(|error| format!("{error:?}"))?;
    live.asks_for(&format!("{request:?}"), COMMAND_TYPE_MARKET, &payload)
}

/// The frame of `dispatch-market`, `market.rs`: a list, a settled change or `refused`.
pub(super) fn reply(
    (action, code): (u8, u8),
    offer: [u8; 16],
    rows: Vec<MarketRow>,
) -> TestResult<Vec<u8>> {
    let reply = MarketReply {
        action,
        code,
        offer,
        rows,
    };
    Ok(market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?)
}

#[test]
fn own_offers_and_history_show_every_page_in_two_tables() -> TestResult {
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
            // The second page follows by itself.
            let id = asks(&mut live, 3, 1, none)?;
            let last = vec![
                offer(40, GIANT_SWORD, 1, 5, 17000, 1),
                offer(41, AXE, 2, 8, 90, 1),
            ];
            live.server.accept(id, &reply((3, 1), none, last)?)?;
            live.shows("Sell Offers (33):")?;
            live.shows("Buy Offers (1):")?;
            live.shows("4,000")?;
            live.shows("85,000")?;

            // Sorted by the piece price, the cheapest offer is the first row.
            live.client
                .click("Piece Price", |app| named(app, "sell.2"))?;
            live.shows("720")?;
            live.shows("Battle Axe")?;
            live.client
                .click("the axe", |app| list_row(app, "market.offers.sell", 0))?;
            let cancelled = offer(41, AXE, 2, 8, 90, 1).offer;
            for refused in [true, false] {
                live.client
                    .click("Cancel Offer", |app| named(app, "market.offer.cancel.sell"))?;
                let id = asks(&mut live, 7, 0, cancelled)?;
                if refused {
                    live.server.accept(id, &reply((0, 6), none, Vec::new())?)?;
                    live.shows("Market refused: offer is no longer available")?;
                    live.shows("720")?;
                } else {
                    live.server
                        .accept(id, &reply((7, 1), cancelled, Vec::new())?)?;
                }
            }
            // A settled change reads the list again from its first page.
            let id = asks(&mut live, 3, 0, none)?;
            let left = vec![offer(40, GIANT_SWORD, 1, 5, 17000, 1)];
            live.server.accept(id, &reply((3, 1), none, left)?)?;
            live.shows("Sell Offers (0):")?;
            live.shows("Buy Offers (1):")?;
            assert!(!live.says("720"), "the cancelled offer stays");

            live.client
                .click("Offer History", |app| named(app, "market.tab.history"))?;
            let id = asks(&mut live, 4, 0, none)?;
            let ended = vec![
                offer(41, AXE, 2, 8, 90, 3),
                offer(50, FIRE_SWORD, 1, 6, 3900, 2),
            ];
            live.server.accept(id, &reply((4, 1), none, ended)?)?;
            for text in ["720", "Cancelled", "23,400", "Accepted"] {
                live.shows(text)?;
            }
            assert!(!live.says("85,000"), "an own offer stays in the history");
        }
        Ok(())
    })
}

/// `t_market.lua`, `configureList`: the names of Tibia, the weapon categories one below the
/// other, and the weapons of all of them in the last row.
#[test]
fn the_categories_have_tibias_names_and_the_last_row_lists_every_weapon() -> TestResult {
    scenario(|| {
        let mut live = Live::opened_by(SIZES[1], "shell.market", &[CAPABILITY_MARKET_V1], &[])?;
        let page = |page, has_next, items| Reply::Catalogue {
            items,
            categories: [
                "Ammunition",
                "Armour",
                "Axes",
                "Headwear",
                "Swords",
                "Unclassified",
            ]
            .map(String::from)
            .to_vec(),
            page,
            has_next,
        };
        let armour = || ware(3357, "Plate Armor", "Armour", 0);
        answers(
            &mut live,
            "the catalogue",
            &catalogue(Filter::default()),
            &page(0, false, vec![armour()]),
        )?;
        live.shows("Plate Armor")?;
        let rows: Vec<String> = (0..8)
            .map_while(|row| {
                let cell = list_row(&mut live.client.app, "market.categories", row)?;
                let world = live.client.app.world();
                let children = world.get::<Children>(cell)?;
                children
                    .iter()
                    .find_map(|child| Some(world.get::<Text>(child)?.0.clone()))
            })
            .collect();
        assert_eq!(
            rows,
            [
                "All",
                "Armors",
                "Helmets and Hats",
                "Weapons: Ammo",
                "Weapons: Axes",
                "Weapons: Swords",
                "Weapons: All",
            ]
        );

        live.client
            .click_scrolled("every weapon", |app| list_row(app, "market.categories", 6))?;
        let mut full: Vec<Ware> = (1..32)
            .map(|number| ware(5000 + number, "Plate Armor", "Armour", 0))
            .collect();
        full.push(ware(AXE, "Battle Axe", "Axes", 0));
        answers(
            &mut live,
            "the whole catalogue",
            &catalogue(Filter::default()),
            &page(0, true, full),
        )?;
        // One weapon does not fill the list, so the next page follows by itself.
        answers(
            &mut live,
            "the next page",
            &Query::Catalogue {
                filter: Filter::default(),
                page: 1,
            },
            &page(1, false, vec![ware(FIRE_SWORD, "Fire Sword", "Swords", 30)]),
        )?;
        live.client.wait("both weapons", |app| {
            hovers(app, "3x Battle Axe") && hovers(app, "3x Fire Sword")
        })?;
        assert!(!hovers(&mut live.client.app, "3x Plate Armor"));

        live.client
            .click_scrolled("every item", |app| list_row(app, "market.categories", 0))?;
        answers(
            &mut live,
            "the catalogue again",
            &catalogue(Filter::default()),
            &page(0, false, vec![armour()]),
        )?;
        live.client
            .wait("the armour", |app| hovers(app, "3x Plate Armor"))
    })
}
