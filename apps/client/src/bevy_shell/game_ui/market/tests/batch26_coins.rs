//! Coins bought and sold for gold with the pointer and the keyboard, on a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::{
        live_client_tests::Live,
        parts::{Amount, Cell},
    },
};
use bevy::{prelude::*, ui::InteractionDisabled};
use oteryn_client_runtime::{
    CommandStatus,
    coin_market::{self as wire, Request},
};
use oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1;

const SELLS: &str = "coin_market.offers.sell";
const BUYS: &str = "coin_market.offers.buy";
const NOTICE: &str = "coin_market.notice";

const fn offer(last: u8) -> [u8; 16] {
    [1, 0x90, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, last]
}

fn uuid(id: &[u8; 16]) -> String {
    let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Waits until the button can be pressed, so no answer is on its way.
fn free(live: &mut Live, name: &str) -> TestResult {
    live.client.wait(name, |app| {
        named(app, name)
            .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_none())
    })
}
fn press(live: &mut Live, name: &str) -> TestResult {
    free(live, name)?;
    live.client.click(name, |app| named(app, name))
}
fn stopped(live: &mut Live, name: &str) -> TestResult {
    live.client.wait("the button to stop", |app| {
        named(app, name)
            .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
    })
}

/// Types over the number of an amount control.
fn write(live: &mut Live, name: &str, text: &str) -> TestResult {
    let field = |app: &mut App| {
        let amount = named(app, name)?;
        Some(app.world().get::<Amount>(amount)?.field())
    };
    live.client.option_type(name, field, text)
}

/// Chooses a row of a list.
fn pick(live: &mut Live, list: &str, row: usize) -> TestResult {
    live.client.click(list, |app| {
        let list = named(app, list)?;
        let world = app.world_mut();
        world
            .query::<(Entity, &Cell)>()
            .iter(world)
            .find_map(|(entity, cell)| {
                (cell.list() == list && cell.index() == Some(row)).then_some(entity)
            })
    })
}

fn reads(live: &mut Live, name: &str, part: &str) -> TestResult {
    live.reads(part, |app| named(app, name))
}

fn asks(live: &mut Live) -> TestResult<(u64, Request)> {
    let (id, payload) = live.request(wire::COMMAND)?;
    let request = wire::decode(&payload).map_err(|error| format!("{error:?}"))?;
    Ok((id, request))
}

/// `execute` of `gameplay_transport/coin_market.rs` accepts every request and answers with JSON.
fn answer(live: &mut Live, id: u64, reply: &serde_json::Value) -> TestResult {
    let payload = wire::encode_reply(&reply.to_string()).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &payload)
}

/// The next command must read the book; answers as `view` of `durability/coin_market.rs`, which
/// lists the buy offers first.
fn book(live: &mut Live) -> TestResult {
    let (id, request) = asks(live)?;
    assert_eq!(request, Request::default());
    let offers: Vec<_> = [
        (1, "buy", 90),
        (2, "buy", 80),
        (3, "sell", 100),
        (4, "sell", 110),
    ]
    .into_iter()
    .map(|(last, side, price)| {
        serde_json::json!({
            "offer": uuid(&offer(last)), "name": "Trader", "side": side, "amount": 50,
            "remaining": 50, "price": price, "state": 1, "expires": 1_800_000_000_u64,
        })
    })
    .collect();
    let reply = serde_json::json!({
        "result": "ok", "offers": offers, "next_offer_cursor": null, "recent_operations": [],
    });
    answer(live, id, &reply)?;
    free(live, "coin_market.tab.market")?;
    // The cheapest sell offer and the dearest buy offer stand first.
    reads(live, SELLS, "110")?;
    reads(live, BUYS, "2027-01-15 08:00:00")
}

/// The Coin Market of the session, opened with its key.
fn opened(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &[CAPABILITY_DEPOT_V1, wire::CAPABILITY], &[])?;
    live.client.wait("the Market of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.market_panel().selected)
    })?;
    live.client.press_chord("CTRL+ALT+F8")?;
    book(&mut live)?;
    Ok(live)
}

/// Takes 25 coins of the chosen offer; returns the request, sent with one press.
fn take(live: &mut Live, button: &str, row: u8) -> TestResult<(u64, Request)> {
    press(live, button)?;
    let (id, request) = asks(live)?;
    assert_eq!(
        request,
        Request {
            action: 5,
            amount: 25,
            offer: offer(row),
            operation: request.operation,
            ..Request::default()
        }
    );
    // The buttons wait for the answer, and nothing is told before it.
    stopped(live, button)?;
    let notice = named(&mut live.client.app, NOTICE)
        .and_then(|notice| live.client.app.world().get::<Text>(notice));
    assert_eq!(notice.map(|text| text.0.as_str()), Some(""));
    Ok((id, request))
}

/// The finished operation as `detail` of `durability/coin_market.rs` reports it.
fn settled(request: &Request, kind: &str, price: u64, balance: &str) -> serde_json::Value {
    let operation = uuid(&request.operation);
    serde_json::json!({
        "result": "ok", "operation": operation, "kind": kind, "amount": 25, "price": price,
        "pending": false, "error": "",
        "receipt": {"result": "ok", "receipt": {
            "operation_id": operation, "kind": kind, "amount": "25",
            "transferable_after": balance, "non_transferable_after": "0", "reserved_after": "0",
            "occurred_at": "2026-12-29T12:00:00Z",
        }},
    })
}

#[test]
fn coins_are_bought_and_sold_once_at_the_chosen_offer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            pick(&mut live, SELLS, 1)?;
            reads(&mut live, "coin_market.amount.sell", "Total: 2,750")?;
            // Coins go in packs of 25.
            write(&mut live, "coin_market.amount.sell", "30")?;
            stopped(&mut live, "coin_market.accept.sell")?;
            write(&mut live, "coin_market.amount.sell", "25")?;
            let (id, request) = take(&mut live, "coin_market.accept.sell", 4)?;
            answer(&mut live, id, &settled(&request, "settle", 110, "175"))?;
            // The next command reads the book again: the trade was sent once.
            book(&mut live)?;
            pick(&mut live, BUYS, 1)?;
            reads(&mut live, "coin_market.amount.buy", "Total: 2,000")?;
            let (id, sold) = take(&mut live, "coin_market.accept.buy", 2)?;
            assert_ne!(sold.operation, request.operation);
            answer(&mut live, id, &settled(&sold, "reserve_take", 80, "150"))?;
            book(&mut live)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_coin_trade_says_why_and_is_not_sent_again() -> TestResult {
    const WHY: &str = "You do not have enough gold for this trade and its fee.";
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            pick(&mut live, SELLS, 1)?;
            let (id, _) = take(&mut live, "coin_market.accept.sell", 4)?;
            let refused = serde_json::json!({"result": "insufficient_gold"});
            answer(&mut live, id, &refused)?;
            book(&mut live)?;
            reads(&mut live, NOTICE, WHY)?;
            assert!(named(&mut live.client.app, "coin_market.retry").is_none());
            // The next command is the player's own.
            press(&mut live, "coin_market.tab.market")?;
            book(&mut live)?;
        }
        Ok(())
    })
}

#[test]
fn a_coin_offer_is_created_listed_and_cancelled() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            stopped(&mut live, "coin_market.create")?;
            live.client.option_type(
                "the piece price",
                |app| named(app, "coin_market.price"),
                "120",
            )?;
            reads(&mut live, "coin_market.create_form", "+3,000")?;
            reads(&mut live, "coin_market.create_form", "+2,925")?;
            press(&mut live, "coin_market.create")?;
            let (id, request) = asks(&mut live)?;
            assert_eq!(
                request,
                Request {
                    action: 3,
                    amount: 25,
                    price: 120,
                    operation: request.operation,
                    ..Request::default()
                }
            );
            answer(&mut live, id, &settled(&request, "reserve", 120, "25"))?;
            book(&mut live)?;

            press(&mut live, "coin_market.tab.own")?;
            let own = Request {
                action: 2,
                ..Request::default()
            };
            let (id, request) = asks(&mut live)?;
            assert_eq!(request, own);
            let listed = serde_json::json!({
                "result": "ok", "next_offer_cursor": null, "recent_operations": [],
                "offers": [{
                    "offer": uuid(&offer(5)), "name": "Trader", "side": "sell", "amount": 25,
                    "remaining": 25, "price": 120, "state": 1, "expires": 1_800_000_000_u64,
                }],
            });
            answer(&mut live, id, &listed)?;
            reads(&mut live, SELLS, "Active")?;
            press(&mut live, "coin_market.cancel.sell")?;
            let (id, request) = asks(&mut live)?;
            assert_eq!((request.action, request.offer), (6, offer(5)));
            answer(&mut live, id, &settled(&request, "release", 120, "50"))?;
            let (id, request) = asks(&mut live)?;
            assert_eq!(request, own);
            let none = serde_json::json!({
                "result": "ok", "offers": [], "next_offer_cursor": null, "recent_operations": [],
            });
            answer(&mut live, id, &none)?;

            press(&mut live, "coin_market.tab.history")?;
            let (id, request) = asks(&mut live)?;
            assert_eq!(request.action, 7);
            let history = serde_json::json!({
                "result": "ok", "next_cursor": null, "history": [{
                    "occurred_at": "2026-12-29T12:00:00Z", "kind": "release",
                    "available_delta": "25",
                }],
            });
            answer(&mut live, id, &history)?;
            reads(&mut live, "coin_market.history", "2026-12-29 12:00:00")?;
        }
        Ok(())
    })
}
