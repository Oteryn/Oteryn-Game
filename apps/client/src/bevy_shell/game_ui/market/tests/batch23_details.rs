//! The Details page of the market by the pointer over a real session: the page asks for its own
//! statistics, shows the newer reply and keeps its numbers when the server refuses the next one.
use super::super::{Action, Kind};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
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

fn click(client: &mut Client, what: &str, wanted: impl Fn(&Kind) -> bool) -> TestResult {
    client.click_scrolled(what, |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Action)>()
            .iter(world)
            .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
    })
}

/// The market has no query under way.
fn settled(app: &App) -> bool {
    Live::play(app).is_some_and(|play| play.link.market_panel().details.pending.is_none())
}

/// Both side rows of the Details page.
fn rows(app: &mut App, buy: &str, sell: &str) -> bool {
    text_where(app, |text| text == buy).is_some() && text_where(app, |text| text == sell).is_some()
}

/// The queries for the item, without the catalogue pages.
fn item_queries(live: &Answered) -> Vec<Vec<u8>> {
    let mut sent = live.sent(COMMAND_TYPE_MARKET_DETAILS);
    sent.retain(|payload| !matches!(decode_query(payload), Ok(Query::Catalogue { .. })));
    sent
}

#[test]
fn the_market_details_show_the_newer_statistics_and_survive_a_refusal() -> TestResult {
    const BUY: &str = "Buy offers: 90–311 gold · average 167 · 3 trades · 9 units";
    const SELL: &str = "Sell offers: 400–400 gold · average 400 · 1 trades · 5 units";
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
            click(&mut live.client, "the item", |kind| {
                matches!(kind, Kind::Item(0))
            })?;
            live.until("the book of the item", |app| {
                settled(app)
                    && Live::play(app)
                        .is_some_and(|play| play.link.market_panel().details.statistics.is_some())
            })?;
            assert!(
                text_where(&mut live.client.app, |text| text.contains("· average ")).is_none(),
                "the statistics are shown before the Details page is open"
            );

            click(&mut live.client, "Details", |kind| {
                matches!(kind, Kind::Statistics)
            })?;
            live.until("the newer statistics", |app| {
                settled(app) && rows(app, BUY, SELL)
            })?;
            assert!(
                text_where(&mut live.client.app, |text| {
                    text.starts_with(
                        "30-day completed trades (server snapshot): 4 · 14 units · min 90 · \
                         max 400 · average 225",
                    )
                })
                .is_some(),
                "the totals of both sides are missing"
            );

            click(&mut live.client, "Details again", |kind| {
                matches!(kind, Kind::Statistics)
            })?;
            live.until("the refusal beside the kept numbers", |app| {
                settled(app)
                    && text_where(app, |text| text == REFUSED).is_some()
                    && rows(app, BUY, SELL)
            })?;
            assert_eq!(
                item_queries(&live),
                [book.clone(), statistics.clone(), statistics.clone()]
            );

            click(&mut live.client, "Offers", |kind| {
                matches!(kind, Kind::Browse)
            })?;
            live.until("the offers instead of the statistics", |app| {
                !rows(app, BUY, SELL) && text_where(app, |text| text == "No offers").is_some()
            })?;
        }
        Ok(())
    })
}
