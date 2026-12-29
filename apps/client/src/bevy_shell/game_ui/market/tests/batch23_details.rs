//! The Details page of the market by the pointer over a real session: the page asks for its own
//! statistics, shows the newer reply and keeps its numbers when the server refuses the next one.
use super::list_row;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::{
        Live,
        batch23_answers::{Answered, join, text_where, toolbar},
    },
};
use bevy::prelude::*;
use oteryn_session::market_details::{
    COMMAND_TYPE_MARKET_DETAILS, PriceSummary, Query, Reply, STATISTICS_RATE_LIMITED, Statistics,
    Ware, decode_query, encode_query, encode_reply,
};

const BLADE: u32 = 42;
/// The server counts the trades of the last 30 days.
const WINDOW_US: i64 = 2_592_000_000_000;

fn side(trades: u64, units: u64, prices: [u64; 3]) -> PriceSummary {
    let [minimum, average, maximum] = prices;
    PriceSummary {
        trades,
        units,
        minimum: Some(minimum),
        maximum: Some(maximum),
        average: Some(average),
    }
}

/// One buy trade at 90 gold, as the book of the item carries it.
fn earlier() -> Statistics {
    Statistics {
        buy: side(1, 2, [90, 90, 90]),
        sell: PriceSummary::default(),
        definition: BLADE,
        as_of_us: WINDOW_US,
        since_us: 0,
        trades: 1,
        units: 2,
        minimum: Some(90),
        maximum: Some(90),
        average: Some(90),
    }
}

/// Three buy trades at 90, 100 and 311 gold and one sell trade at 400. The averages are
/// floor(501 / 3) = 167 and floor(901 / 4) = 225: per trade, not per unit.
fn later() -> Statistics {
    Statistics {
        buy: side(3, 9, [90, 167, 311]),
        sell: side(1, 5, [400, 400, 400]),
        definition: BLADE,
        as_of_us: WINDOW_US + 1,
        since_us: 1,
        trades: 4,
        units: 14,
        minimum: Some(90),
        maximum: Some(400),
        average: Some(225),
    }
}

/// `gameplay_transport/market/reply.rs` of dispatch-core answers these queries with the numbers
/// of `durability/market/projection.rs`; `connection/routing/market.rs` of dispatch refuses a
/// statistics read that comes too soon.
fn serve(query: Query, statistics_read: &mut u32) -> Option<Vec<u8>> {
    let reply = match query {
        Query::Catalogue { page, .. } => Reply::Catalogue {
            items: vec![Ware {
                definition: BLADE,
                name: "Test blade".into(),
                categories: vec!["Swords".into()],
                vocations: None,
                level: Some(30),
                forge_class: None,
                depot_units: 4,
                appearance: None,
            }],
            categories: vec!["Swords".into()],
            page,
            has_next: false,
        },
        Query::Book { definition, page } => Reply::Book {
            definition,
            page,
            rows: Vec::new(),
            statistics: earlier(),
            has_next: false,
        },
        Query::Statistics { .. } => {
            *statistics_read += 1;
            if *statistics_read == 1 {
                Reply::Statistics(later())
            } else {
                Reply::Refused {
                    code: STATISTICS_RATE_LIMITED,
                }
            }
        }
    };
    encode_reply(&reply).ok()
}

/// The market has no query under way.
fn settled(app: &App) -> bool {
    Live::play(app).is_some_and(|play| play.link.market_panel().details.pending.is_none())
}

/// The numbers of the Details page: transactions, highest, average and lowest price of the buy
/// side, then of the sell side.
fn numbers(app: &mut App) -> Vec<String> {
    let Some(page) = named(app, "market.details") else {
        return Vec::new();
    };
    let world = app.world();
    let children = |entity| {
        world
            .get::<Children>(entity)
            .into_iter()
            .flat_map(|c| c.iter())
    };
    let values: Vec<_> = children(page)
        .filter_map(|line| children(line).nth(1))
        .filter_map(|value| world.get::<Text>(value))
        .map(|text| text.0.clone())
        .collect();
    values
        .iter()
        .skip(values.len().saturating_sub(8))
        .cloned()
        .collect()
}

/// The queries for the item, without the catalogue pages.
fn item_queries(live: &Answered) -> Vec<Vec<u8>> {
    let mut sent = live.sent(COMMAND_TYPE_MARKET_DETAILS);
    sent.retain(|payload| !matches!(decode_query(payload), Ok(Query::Catalogue { .. })));
    sent
}

#[test]
fn the_market_details_show_the_newer_statistics_and_survive_a_refusal() -> TestResult {
    const BOOK: [&str; 8] = ["1", "90", "90", "90", "0", "-", "-", "-"];
    const NEWER: [&str; 8] = ["3", "311", "167", "90", "1", "400", "400", "400"];
    const REFUSED: &str = "Too many market statistics requests. Please wait and try again.";
    scenario(|| {
        for statistics in [earlier(), later()] {
            encode_reply(&Reply::Statistics(statistics)).map_err(|error| format!("{error:?}"))?;
        }
        let query = |query| encode_query(&query).map_err(|error| format!("{error:?}"));
        let book = query(Query::Book {
            definition: BLADE,
            page: 0,
        })?;
        let statistics = query(Query::Statistics { definition: BLADE })?;
        for size in SIZES {
            let mut read = 0;
            let mut live =
                join(size, &[6, 63], &[], "shell.market")?.answered(move |kind, payload| {
                    if kind != COMMAND_TYPE_MARKET_DETAILS {
                        return None;
                    }
                    serve(decode_query(payload).ok()?, &mut read)
                });
            live.client
                .click("the Market button", |app| toolbar(app, "shell.market"))?;
            live.until("the catalogue", |app| {
                settled(app) && text_where(app, |text| text == "Test blade").is_some()
            })?;
            live.client
                .click("the item", |app| list_row(app, "market.items", 0))?;
            live.until("the book of the item", |app| {
                settled(app)
                    && Live::play(app)
                        .is_some_and(|play| play.link.market_panel().details.statistics.is_some())
            })?;
            assert!(
                named(&mut live.client.app, "market.details").is_none(),
                "the statistics are shown before the Details page is open"
            );

            live.client
                .click("Details", |app| named(app, "market.tab.details"))?;
            // The page opens at once with the numbers of the book.
            live.client.wait("the numbers of the book", |app| {
                let shown = numbers(app);
                shown == BOOK || shown == NEWER
            })?;
            live.until("the newer statistics", |app| {
                settled(app) && numbers(app) == NEWER
            })?;
            live.client
                .click("Details again", |app| named(app, "market.tab.details"))?;
            live.until("the refusal beside the kept numbers", |app| {
                settled(app)
                    && text_where(app, |text| text == REFUSED).is_some()
                    && numbers(app) == NEWER
            })?;
            assert_eq!(
                item_queries(&live),
                [book.clone(), statistics.clone(), statistics.clone()]
            );

            live.client
                .click("Offers", |app| named(app, "market.tab.browse"))?;
            live.until("the offers instead of the statistics", |app| {
                numbers(app).is_empty() && named(app, "market.offers.sell").is_some()
            })?;
        }
        Ok(())
    })
}
