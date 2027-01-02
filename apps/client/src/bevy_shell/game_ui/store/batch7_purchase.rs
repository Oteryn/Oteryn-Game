//! A purchase and a coin gift with the pointer and the keyboard, on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_client_runtime::coin_transfer;

#[path = "batch26_typed.rs"]
mod batch26_typed;
#[path = "gift_amount.rs"]
mod gift_amount;

const STORE: u32 = 154;
const PURCHASE: u32 = 185;
const LARGE: (&str, &str, u64) = ("store:test-large", "Large box", 100);
const SMALL: (&str, &str, u64) = ("store:test-small", "Small box", 40);
const QUOTE: [u8; 16] = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];

fn action(kind: Kind) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Action)>()
            .iter(world)
            .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
    }
}

fn field(index: usize) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Field)>()
            .iter(world)
            .find_map(|(entity, field)| (field.0 == index).then_some(entity))
    }
}

fn window(app: &mut App) -> Option<Entity> {
    app.world().get_resource::<State>()?.root
}

/// The page of `RuntimeCatalogue` browsing (`dispatch-store`, `store/browse.rs`): two offers,
/// each with its own revision, and no transferable balance.
fn offers(total: u64) -> TestResult<Vec<u8>> {
    let products = [LARGE, SMALL]
        .into_iter()
        .map(|(key, title, price)| browse::Product {
            details: None,
            category: "featured".into(),
            revision: format!("{key}-revision"),
            artwork: browse::Artwork::default(),
            offer: wire::StoreOffer {
                offer_key: key.into(),
                title: title.into(),
                price,
                currency: "TIBIA_COIN".into(),
            },
        })
        .collect();
    let page = browse::Page {
        products,
        transferable: 0,
        transferable_known: false,
        ..page(total)
    };
    page.encode().map_err(|error| format!("{error:?}").into())
}

/// The Store, opened with its shortcut, on the page of the two offers.
fn store(size: [u32; 2], total: u64) -> TestResult<Live> {
    let mut live = Live::new(size, &[STORE], &[])?;
    live.client.wait("the Store of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.store_panel().selected)
    })?;
    live.client.press_chord("CTRL+SHIFT+S")?;
    let (id, _) = live.request(browse::COMMAND_TYPE)?;
    live.reply(id, CommandStatus::Accepted, &offers(total)?)?;
    live.reads(&format!("Coin balance: {total}"), window)?;
    Ok(live)
}

/// Chooses the second offer, clicks Buy and Confirm, and returns the request.
fn buy_small(live: &mut Live) -> TestResult<(u64, wire::StorePurchaseRequest)> {
    let client = &mut live.client;
    client.click_scrolled("the second offer", action(Kind::Product(1)))?;
    live.reads("40 coins", window)?;
    live.client
        .click_scrolled("the Buy button", action(Kind::Buy))?;
    live.reads(
        "Do you want to buy the product \"Small box\" for 40 regular coins?",
        window,
    )?;
    live.client
        .click_scrolled("the Confirm button", action(Kind::Confirm))?;
    let (id, payload) = live.request(PURCHASE)?;
    let request = wire::decode_purchase_request(&payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (
            request.offer_key.as_str(),
            request.catalog_revision.as_str(),
            request.price,
            request.currency.as_str(),
            request.requested_name.as_deref(),
        ),
        (
            SMALL.0,
            "store:test-small-revision",
            SMALL.2,
            "TIBIA_COIN",
            None
        )
    );
    Ok((id, request))
}

/// `game_store.lua`, `acceptWindow` and `g_game.buyStoreOffer(offer.id, ...)`: the confirmed purchase is of the chosen offer at
/// the shown price, and leaves the client once.
#[test]
fn the_chosen_offer_is_bought_once_at_the_price_that_was_confirmed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = store(size, 150)?;
            let (id, request) = buy_small(&mut live)?;
            // `purchase` of `dispatch-store` (`gameplay_transport/store.rs`) after the commit.
            let done = wire::encode_purchase_result(&wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::Accepted,
                order_id: Some(request.purchase_request_id),
                operation_id: Some(request.purchase_request_id),
            })
            .map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Accepted, &done)?;
            // The next command reads the new balance: the purchase itself was sent once.
            let (id, _) = live.request(browse::COMMAND_TYPE)?;
            live.reads("Purchase completed.", window)?;
            live.reply(id, CommandStatus::Accepted, &offers(110)?)?;
            live.reads("Coin balance: 110", window)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_purchase_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = store(size, 150)?;
            let (id, _) = buy_small(&mut live)?;
            // `refusal` of `dispatch-store` (`gameplay_transport/store.rs`): coins spent elsewhere.
            let refused = wire::encode_purchase_result(&wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::InsufficientBalance,
                order_id: None,
                operation_id: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.reply(id, CommandStatus::Accepted, &refused)?;
            live.reads(
                "You do not have enough of the selected currency for this purchase.",
                window,
            )?;
            live.client
                .click_scrolled("the Ok of the refusal", action(Kind::Dismiss))?;
            // The shown offers may be out of date, so they are read again.
            live.request(browse::COMMAND_TYPE)?;
        }
        Ok(())
    })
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

/// Gives 25 coins in the transfer window and returns the number of the first request.
fn review(live: &mut Live, recipient: &str) -> TestResult<u64> {
    let client = &mut live.client;
    client.click_scrolled("the Transfer coins button", action(Kind::Transfer))?;
    client.option_type("the recipient", field(RECIPIENT), recipient)?;
    live.reads("Amount to gift: 25", window)?;
    let client = &mut live.client;
    client.click_scrolled("the Gift button", action(Kind::GiftControl(0)))?;
    let (id, payload) = live.request(coin_transfer::COMMAND)?;
    assert_eq!(
        coin_transfer::decode(&payload).map_err(|error| format!("{error:?}"))?,
        coin_transfer::Request {
            action: 1,
            recipient: recipient.into(),
            amount: 25,
            ..Default::default()
        }
    );
    Ok(id)
}

/// `coin_transfer::execute` (`crates/gameplay/dispatch`) accepts every request and answers with
/// this text.
fn answer(live: &mut Live, id: u64, text: &str) -> TestResult {
    let payload = coin_transfer::encode_reply(text).map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &payload)
}

/// `game_store.lua`, `transferPoints`: the gift goes to the reviewed player with the reviewed
/// amount.
#[test]
fn twenty_five_coins_go_to_the_reviewed_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = store(size, 150)?;
            let id = review(&mut live, "alice")?;
            let quote = uuid(&QUOTE);
            answer(
                &mut live,
                id,
                &format!(
                    r#"{{"result":"ok","quote":"{quote}","recipient":"Alice","amount":"25","expires_in_seconds":60,"transferable":"100","non_transferable":"50"}}"#
                ),
            )?;
            // The server's quote names the same gift, so it goes out without a second question.
            let (id, payload) = live.request(coin_transfer::COMMAND)?;
            let sent = coin_transfer::decode(&payload).map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                sent,
                coin_transfer::Request {
                    action: 2,
                    recipient: "Alice".into(),
                    amount: 25,
                    quote: QUOTE,
                    operation: sent.operation,
                }
            );
            let operation = uuid(&sent.operation);
            answer(
                &mut live,
                id,
                &format!(
                    r#"{{"result":"ok","operation":"{operation}","kind":"transfer","amount":25,"price":0,"pending":false,"error":"","receipt":{{"result":"ok","receipt":{{"operation_id":"{operation}","kind":"transfer","amount":"25","transferable_after":"75","non_transferable_after":"50","reserved_after":"0","occurred_at":"2026-12-29T12:00:00Z"}}}}}}"#
                ),
            )?;
            // The next command reads the new balance: the gift itself was sent once.
            live.request(browse::COMMAND_TYPE)?;
            live.reads("Gift receipt:", window)?;
            assert!(!live.says(&operation), "the number of the gift");
            live.reads("Balance after: 125", window)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_gift_says_why_and_offers_no_confirmation() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = store(size, 150)?;
            let id = review(&mut live, "Bob")?;
            answer(&mut live, id, r#"{"result":"insufficient_transferable"}"#)?;
            live.reads(
                "You do not have enough transferable coins for this gift.",
                window,
            )?;
            let app = &mut live.client.app;
            assert!(action(Kind::GiftControl(3))(app).is_none(), "a retry");
            live.client
                .click_scrolled("the Ok of the refusal", action(Kind::Dismiss))?;
            live.client.wait("the box has gone", |app| {
                action(Kind::Dismiss)(app).is_none()
            })?;
        }
        Ok(())
    })
}
