//! Coins bought and sold for gold with the pointer and the keyboard, on a real session.
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::Live,
};
use bevy::ui::InteractionDisabled;
use oteryn_client_runtime::{
    CommandStatus,
    coin_market::{self as wire, Request},
};
use oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1;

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

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .click_scrolled(caption, |app| button_captioned(app, caption))
}

/// Types over the field: 0 is the amount and 2 the row of the offer.
fn write(live: &mut Live, index: usize, text: &str) -> TestResult {
    let name = format!("coin_market.field.{index}");
    live.client
        .option_type(&name, |app| named(app, &name), text)
}

fn reads(live: &mut Live, part: &str) -> TestResult {
    live.reads(part, |app| named(app, "coin_market.server"))
}

fn says(live: &mut Live, part: &str) -> bool {
    named(&mut live.client.app, "coin_market.server")
        .and_then(|text| live.client.app.world().get::<bevy::prelude::Text>(text))
        .is_some_and(|text| text.0.contains(part))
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
    reads(live, "4. sell 50 coins at 110 gold each")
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

/// Takes 25 coins of the offer in this row after the review; returns the confirmed request.
fn take(live: &mut Live, row: u8, review: &str) -> TestResult<(u64, Request)> {
    write(live, 0, "25")?;
    write(live, 2, &row.to_string())?;
    press(live, "Review take")?;
    reads(live, review)?;
    press(live, "Confirm reviewed terms")?;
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
    // The reviewed terms stay in place and the buttons wait for the answer.
    live.client
        .wait("the buttons to wait for the answer", |app| {
            button_captioned(app, "Confirm reviewed terms")
                .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_some())
        })?;
    reads(live, review)?;
    assert!(!says(live, "Server confirmed") && !says(live, "Balance after"));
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

const BUY: &str = "REVIEW Buy from sell offer: 25 coins, 110 gold each, total 2750 gold";
const SELL: &str = "REVIEW Sell into buy offer: 25 coins, 80 gold each, total 2000 gold";

#[test]
fn coins_are_bought_and_sold_once_at_the_chosen_offer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            // A reviewed trade holds only for the terms the player has read.
            write(&mut live, 0, "25")?;
            write(&mut live, 2, "4")?;
            press(&mut live, "Review take")?;
            reads(&mut live, BUY)?;
            write(&mut live, 0, "30")?;
            press(&mut live, "Confirm reviewed terms")?;
            reads(&mut live, "Terms changed: review again")?;

            let (id, request) = take(&mut live, 4, BUY)?;
            answer(&mut live, id, &settled(&request, "settle", 110, "175"))?;
            reads(&mut live, "Balance after: 175")?;
            // The next command is the player's own: the trade was sent once.
            press(&mut live, "Book")?;
            book(&mut live)?;
            let (id, sold) = take(&mut live, 2, SELL)?;
            assert_ne!(sold.operation, request.operation);
            answer(&mut live, id, &settled(&sold, "reserve_take", 80, "150"))?;
            reads(&mut live, "Balance after: 150")?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_coin_trade_says_why_and_needs_a_new_review() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            let (id, _) = take(&mut live, 4, BUY)?;
            let refused = serde_json::json!({"result": "insufficient_gold"});
            answer(&mut live, id, &refused)?;
            reads(
                &mut live,
                "You do not have enough gold for this trade and its fee.",
            )?;
            // Neither a second confirmation nor a retry leaves the client: the next command
            // reads the book.
            press(&mut live, "Confirm reviewed terms")?;
            press(&mut live, "Retry confirmation")?;
            press(&mut live, "Book")?;
            book(&mut live)?;
        }
        Ok(())
    })
}
