//! A purchase with the character's Cosmetic Tokens in place of coins, on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_client_runtime::cui3::store::cosmetic_tokens;

const STORE: u32 = 154;
const COIN_PURCHASE: u32 = 185;
const FIRST: (&str, &str, u64) = ("store:test-widow", "Widow Queen", 90);
const SECOND: (&str, &str, u64) = ("store:test-boar", "War Boar", 40);

fn action(kind: Kind) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Action)>()
            .iter(world)
            .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
    }
}

/// The page of `store/browse.rs` (`dispatch-store`): two mounts, which tokens may pay for.
fn mounts() -> Result<Vec<u8>, String> {
    let products = [FIRST, SECOND]
        .into_iter()
        .map(|(key, title, price)| browse::Product {
            details: None,
            category: "cosmetics.mounts".into(),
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
    let mut page = browse::Page {
        products,
        transferable: 0,
        transferable_known: false,
        ..page(700)
    };
    // A page names the category of each of its products.
    page.categories.push(browse::Category {
        key: "cosmetics.mounts".into(),
        parent: "cosmetics".into(),
        title: "Mounts".into(),
    });
    page.encode().map_err(fault)
}

/// `store/cosmetic_tokens.rs` (`dispatch-store`): the first purchase is made, and the second
/// finds that the tokens were spent elsewhere.
fn sell(payload: &[u8], tokens: &mut u64, sold: &mut bool) -> Result<Vec<u8>, String> {
    let request = wire::decode_purchase_request(payload).map_err(fault)?;
    let accepted = !std::mem::replace(sold, true);
    if accepted {
        *tokens -= request.price;
    }
    let id = accepted.then_some(request.purchase_request_id);
    wire::encode_purchase_result(&wire::StorePurchaseResult {
        code: if accepted {
            wire::StorePurchaseCode::Accepted
        } else {
            wire::StorePurchaseCode::InsufficientBalance
        },
        order_id: id,
        operation_id: id,
    })
    .map_err(fault)
}

/// Clicks Buy and Confirm, and checks the purchase of the second mount with tokens.
fn buy(played: &mut Played) -> TestResult {
    played
        .client
        .click_scrolled("the Buy button", action(Kind::Buy))?;
    played.reads("Do you want to buy the product \"War Boar\" for 40 cosmetic tokens?")?;
    let early = played.unread(cosmetic_tokens::PURCHASE);
    assert!(early.is_empty(), "bought without the confirmation");
    played
        .client
        .click_scrolled("the Confirm button", action(Kind::Confirm))?;
    let payload = played.sent(cosmetic_tokens::PURCHASE)?;
    let request = wire::decode_purchase_request(&payload).map_err(fault)?;
    assert_eq!(
        (
            request.offer_key.as_str(),
            request.catalog_revision.as_str(),
            request.price,
            request.currency.as_str(),
        ),
        (
            SECOND.0,
            "store:test-boar-revision",
            SECOND.2,
            cosmetic_tokens::CURRENCY
        )
    );
    Ok(())
}

#[test]
fn the_second_mount_is_paid_with_tokens_and_no_coins() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut tokens = 250_u64;
            let mut sold = false;
            let script = move |kind: u32, payload: &[u8]| {
                match kind {
                    browse::COMMAND_TYPE => mounts(),
                    cosmetic_tokens::BALANCE => Ok(tokens.to_le_bytes().to_vec()),
                    cosmetic_tokens::PURCHASE => sell(payload, &mut tokens, &mut sold),
                    _ => Err("no command of this window".into()),
                }
                .map(Answer::accept)
            };
            let capabilities = [STORE, cosmetic_tokens::CAPABILITY];
            let mut played = Played::new(size, &capabilities, &[], script)?;
            played.client.wait("the tokens of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.store_panel().token_supported)
            })?;
            played.client.press_chord("CTRL+SHIFT+S")?;
            played.reads("Cosmetic Tokens (this character): 250")?;

            played
                .client
                .click_scrolled("the second mount", action(Kind::Product(1)))?;
            played.reads("40 coins")?;
            played
                .client
                .click_scrolled("the token price", action(Kind::TokenPayment))?;
            played.reads("40 tokens")?;
            buy(&mut played)?;
            played.reads("Purchase completed.")?;
            // The new balance is the server's answer after the purchase.
            played.texts("the spent tokens and the kept coins", |texts| {
                ["Cosmetic Tokens (this character): 210", "Coin balance: 700"]
                    .iter()
                    .all(|part| texts.iter().any(|text| text == part))
            })?;
            played
                .client
                .click_scrolled("the Ok of the purchase", action(Kind::Dismiss))?;

            buy(&mut played)?;
            played.reads("You do not have enough of the selected currency for this purchase.")?;
            assert!(
                played.unread(COIN_PURCHASE).is_empty(),
                "coins were charged"
            );
        }
        Ok(())
    })
}
