//! Trading in the Market with the pointer and the keyboard, on a real session.
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::Live,
    owner::HostOwner,
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    CommandStatus,
    market::{
        market::{self, MarketReply, MarketRequest, MarketRow},
        market_details::{self as details, Filter, Query, Reply, Statistics, Ware},
    },
};
use oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1;

const CAPABILITIES: [u32; 2] = [CAPABILITY_DEPOT_V1, market::CAPABILITY_MARKET_V1];
const BLADE: u32 = 42;
/// The Market has no key of its own; the player gave it this one.
const MARKET_KEY: &str = "CTRL+SHIFT+F9";
const BUY: u8 = 1;
const SELL: u8 = 2;
/// The two offers a player can take: each is the second one of its list.
const FROM_SELLER: [u8; 16] = offer_id(2);
const TO_BUYER: [u8; 16] = offer_id(4);
const PLACED: [u8; 16] = offer_id(5);

const fn offer_id(first: u8) -> [u8; 16] {
    let mut id = [7; 16];
    id[0] = first;
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn row(offer: [u8; 16], side: u8, amount: u32, price: u64) -> MarketRow {
    MarketRow {
        offer,
        definition: BLADE,
        side,
        amount,
        price,
        state: 1,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: true,
    }
}

/// The book: sell offers from the cheapest, buy offers from the dearest.
fn book(from_seller: u32, to_buyer: u32) -> Vec<MarketRow> {
    vec![
        row(offer_id(1), SELL, 5, 750),
        row(FROM_SELLER, SELL, from_seller, 777),
        row(offer_id(3), BUY, 9, 600),
        row(TO_BUYER, BUY, to_buyer, 500),
    ]
}

fn window(app: &mut App) -> Option<Entity> {
    named(app, "market.window")
}

/// The "Buy…" button beside the selection button of this offer.
fn buy_button(app: &mut App, index: usize) -> Option<Entity> {
    let select = named(app, &format!("market.offer.select.{index}"))?;
    let world = app.world();
    let actions = world.get::<ChildOf>(select)?.parent();
    world.get::<Children>(actions)?.iter().find(|entity| {
        world
            .get::<Name>(*entity)
            .is_some_and(|name| name.as_str() == "market.purchase.row")
    })
}

fn press(live: &mut Live, name: &str) -> TestResult {
    live.client.option_press(name, |app| named(app, name))
}

fn write(live: &mut Live, name: &str, text: &str) -> TestResult {
    live.client.option_type(name, |app| named(app, name), text)
}

fn intent(action: u8) -> MarketRequest {
    MarketRequest {
        action,
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    }
}

/// The next command must be exactly this trade request.
fn trade(live: &mut Live, expected: MarketRequest) -> TestResult<u64> {
    let (id, payload) = live.request(market::COMMAND_TYPE_MARKET)?;
    let request = market::decode_request(&payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(request, expected);
    Ok(id)
}

/// Answers a trade request as `execute` of `dispatch-market` (`gameplay_transport/market.rs`);
/// a refusal carries the action 0.
fn settle(live: &mut Live, id: u64, action: u8, code: u8, offer: [u8; 16]) -> TestResult {
    let reply = market::encode_reply(&MarketReply {
        action,
        code,
        offer,
        rows: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &reply)
}

/// The next command must be this read; answers it as `project` of `dispatch-market`
/// (`gameplay_transport/market/details.rs`).
fn read(live: &mut Live, expected: &Query, reply: &Reply) -> TestResult {
    let (id, payload) = live.request(details::COMMAND_TYPE_MARKET_DETAILS)?;
    let query = details::decode_query(&payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(&query, expected);
    let reply = details::encode_reply(reply).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &reply)
}

fn read_book(live: &mut Live, rows: Vec<MarketRow>) -> TestResult {
    let query = Query::Book {
        definition: BLADE,
        page: 0,
    };
    let reply = Reply::Book {
        definition: BLADE,
        page: 0,
        rows,
        statistics: Statistics {
            definition: BLADE,
            as_of_us: 2_592_000_000_000,
            ..Default::default()
        },
        has_next: false,
    };
    read(live, &query, &reply)
}

/// Gives the Market its key in both chat modes, as the hotkey page does.
fn give_market_key(live: &mut Live) -> TestResult {
    let mut owner = live.client.app.world_mut().non_send_mut::<HostOwner>();
    let preferences = &mut owner.settings.preferences;
    let chat = preferences.hotkey_contexts.chat_on;
    for mode in [!chat, chat] {
        preferences.select_hotkey_context(mode)?;
        preferences.rebind("0063-market-open", MARKET_KEY)?;
    }
    Ok(())
}

/// The Market, opened with the player's key, on the offers of the item. The depot holds five.
fn offers(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    live.client.wait("the Market of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.market_panel().selected)
    })?;
    give_market_key(&mut live)?;
    live.client.press_chord(MARKET_KEY)?;
    // The key only opens the window, and the window first asks for the whole catalogue.
    let query = Query::Catalogue {
        filter: Filter::default(),
        page: 0,
    };
    let reply = Reply::Catalogue {
        items: vec![Ware {
            definition: BLADE,
            name: "Test blade".into(),
            categories: vec!["Swords".into()],
            vocations: None,
            level: Some(30),
            forge_class: None,
            depot_units: 5,
            appearance: None,
        }],
        categories: vec!["Swords".into()],
        page: 0,
        has_next: false,
    };
    read(&mut live, &query, &reply)?;
    live.client
        .click_scrolled("the item", |app| button_captioned(app, "Test blade"))?;
    read_book(&mut live, book(5, 8))?;
    // Five pieces at 777 gold.
    live.reads("3885", window)?;
    Ok(live)
}

/// Buys three of the five pieces of the second sell offer and returns the request's number.
fn buy_three(live: &mut Live) -> TestResult<u64> {
    live.client
        .click_scrolled("the second sell offer", |app| buy_button(app, 1))?;
    write(live, "market.purchase.quantity", "3")?;
    press(live, "market.purchase.review")?;
    live.reads(
        "Buy 3 × Test blade at 777 gold each (total 2331 gold)?",
        |app| named(app, "market.purchase.confirmation"),
    )?;
    press(live, "market.purchase.confirm")?;
    let accept = MarketRequest {
        offer: FROM_SELLER,
        amount: 3,
        ..intent(8)
    };
    trade(live, accept)
}

/// `market_helpers.lua`, `g_game.acceptMarketOffer`: the request names the chosen offer and the
/// amount, and leaves the client once.
#[test]
fn three_pieces_are_bought_once_from_the_chosen_sell_offer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = offers(size)?;
            let id = buy_three(&mut live)?;
            settle(&mut live, id, 8, 1, FROM_SELLER)?;
            // The next command reads the book again: the purchase itself was sent once.
            read_book(&mut live, book(2, 8))?;
            live.reads("The server confirmed the market request", window)?;
            // Two pieces at 777 gold are left.
            live.reads("1554", window)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_purchase_from_an_offer_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = offers(size)?;
            let id = buy_three(&mut live)?;
            // Code 6: another player took the offer first.
            settle(&mut live, id, 0, 6, [0; 16])?;
            let mut left = book(5, 8);
            left.remove(1);
            read_book(&mut live, left)?;
            live.reads("Market refused: offer is no longer available", window)?;
        }
        Ok(())
    })
}

#[test]
fn three_pieces_are_sold_once_to_the_chosen_buy_offer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = offers(size)?;
            // The page shows the list of the buy offers before the list shows its second row.
            let first = |app: &mut App| named(app, "market.offer.select.2");
            live.client.option_reach("the buy offers", first)?;
            live.client.click_scrolled("the second buy offer", |app| {
                named(app, "market.offer.select.3")
            })?;
            // The buyer wants eight pieces, the depot holds five.
            live.reads("Accept quantity: 1–5", window)?;
            write(&mut live, "market.offer.quantity", "3")?;
            press(&mut live, "market.offer.accept")?;
            let accept = MarketRequest {
                offer: TO_BUYER,
                amount: 3,
                ..intent(8)
            };
            let id = trade(&mut live, accept)?;
            settle(&mut live, id, 8, 1, TO_BUYER)?;
            // The next command reads the book again: the sale itself was sent once.
            read_book(&mut live, book(5, 5))?;
            live.reads("The server confirmed the market request", window)?;
            live.reads("In depot: 2", window)?;
            // Five pieces at 500 gold are still wanted.
            live.reads("2500", window)?;
        }
        Ok(())
    })
}

/// Offers to buy three pieces at 550 gold without a name and returns the request's number.
fn offer_to_buy(live: &mut Live) -> TestResult<u64> {
    press(live, "market.create.buy")?;
    live.reads("Buy offer · Item value: 1 gold", window)?;
    write(live, "market.create.amount", "3")?;
    write(live, "market.create.price", "550")?;
    press(live, "market.create.anonymous")?;
    live.client.wait("the anonymous offer", |app| {
        named(app, "market.create.anonymous")
            .is_some_and(|entity| app.world().get::<bevy::ui::Checked>(entity).is_some())
    })?;
    // `placement_fee` of `crates/gameplay/economy`: 2.5 % of 1650 gold, rounded down.
    live.reads(
        "Buy offer · Item value: 1650 gold · Fee: 41 gold · Debit now: 1691 gold",
        window,
    )?;
    press(live, "market.create.confirm")?;
    let create = MarketRequest {
        definition: BLADE,
        amount: 3,
        price: 550,
        anonymous: true,
        ..intent(5)
    };
    trade(live, create)
}

/// `market_helpers.lua`, `g_game.createMarketOffer`: side, item, amount, price and anonymity.
#[test]
fn an_anonymous_buy_offer_is_placed_once_for_the_shown_fee() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = offers(size)?;
            let id = offer_to_buy(&mut live)?;
            settle(&mut live, id, 5, 1, PLACED)?;
            // The next command reads the book again: the offer itself was sent once.
            let mut rows = book(5, 8);
            rows.insert(3, row(PLACED, BUY, 3, 550));
            read_book(&mut live, rows)?;
            live.reads("The server confirmed the market request", window)?;
            live.client.wait("the placed offer in the book", |app| {
                named(app, "market.offer.select.4").is_some()
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_buy_offer_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = offers(size)?;
            let id = offer_to_buy(&mut live)?;
            // Code 2: the gold does not cover the offer and its fee.
            settle(&mut live, id, 0, 2, [0; 16])?;
            live.reads("Market refused: insufficient funds", window)?;
            press(&mut live, "market.tab.own")?;
            trade(&mut live, intent(3))?;
        }
        Ok(())
    })
}
