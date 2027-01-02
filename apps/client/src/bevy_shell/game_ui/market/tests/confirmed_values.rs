//! What the player confirmed is what the server gets: the typed amount and the pressed offer.
use super::{amount_field, batch7_trading::*, list_row};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::{input::ButtonState, prelude::*, text::EditableText};
use oteryn_client_runtime::{
    CommandStatus,
    market::market::{self, MarketReply, MarketRequest, MarketRow},
};
use std::sync::{Arc, Mutex};

const QUANTITY: &str = "market.offer.quantity.sell";

/// A paste that has not arrived yet, in the amount field.
fn paste(live: &mut Live) -> TestResult<Entity> {
    let app = &mut live.client.app;
    let field = amount_field(app, QUANTITY).ok_or("amount field")?;
    let mut text = app
        .world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?;
    text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
        Mutex::new(None),
    )));
    Ok(field)
}

#[test]
fn an_accepted_offer_takes_the_amount_that_was_still_being_pasted() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = offers(size)?;
            live.client.click_scrolled("the second sell offer", |app| {
                list_row(app, "market.offers.sell", 1)
            })?;
            let field = paste(&mut live)?;
            press(&mut live, "market.offer.accept.sell")?;
            for _ in 0..3 {
                live.client.app.update();
            }
            live.client
                .app
                .world_mut()
                .entity_mut(field)
                .insert(EditableText::new("3"));
            // Before the fix the press took the one piece from before the paste.
            trade(
                &mut live,
                MarketRequest {
                    offer: FROM_SELLER,
                    amount: 3,
                    ..intent(8)
                },
            )?;
        }
        Ok(())
    })
}

fn own(live: &mut Live, page: u32, rows: Vec<MarketRow>) -> TestResult {
    let id = trade(live, MarketRequest { page, ..intent(3) })?;
    let reply = market::encode_reply(&MarketReply {
        action: 3,
        code: 1,
        offer: [0; 16],
        rows,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &reply)
}

fn own_page() -> Vec<MarketRow> {
    (1..=32)
        .map(|number| row(offer_id(number), SELL, u32::from(number), 4000))
        .collect()
}

/// A list that is read again after a change is read to its last page.
#[test]
fn own_offers_are_read_to_the_end_again_after_a_change() -> TestResult {
    scenario(|| {
        let mut live = offers(SIZES[0])?;
        live.client
            .click("My Offers", |app| named(app, "market.tab.own"))?;
        own(&mut live, 0, own_page())?;
        own(&mut live, 1, vec![row(offer_id(40), SELL, 40, 4000)])?;
        live.reads("Sell Offers (33):", window)?;
        live.client.click("the first own offer", |app| {
            list_row(app, "market.offers.sell", 0)
        })?;
        press(&mut live, "market.offer.cancel.sell")?;
        let id = trade(
            &mut live,
            MarketRequest {
                offer: offer_id(1),
                ..intent(7)
            },
        )?;
        settle(&mut live, id, 7, 1, offer_id(1))?;
        let mut first = own_page();
        first.remove(0);
        first.push(row(offer_id(40), SELL, 40, 4000));
        own(&mut live, 0, first)?;
        own(&mut live, 1, vec![row(offer_id(41), SELL, 41, 4000)])?;
        live.reads("Sell Offers (33):", window)?;
        Ok(())
    })
}

/// The mouse button goes down on one offer; the list changes before it goes up.
#[test]
fn a_held_press_does_not_accept_the_offer_that_took_the_place() -> TestResult {
    scenario(|| {
        let mut live = offers(SIZES[0])?;
        let button = "market.offer.accept.sell";
        live.client.click_scrolled("the first sell offer", |app| {
            list_row(app, "market.offers.sell", 0)
        })?;
        live.client.option_reach(button, |app| named(app, button))?;
        let (_, place) = live.client.shown(button, |app| named(app, button))?;
        live.client.move_to(place.center())?;
        live.client.button(ButtonState::Pressed)?;
        let play = Live::play(&live.client.app).ok_or("play")?;
        assert!(play.link.market_query(
            oteryn_client_runtime::market::market_details::Query::Book {
                definition: BLADE,
                page: 0,
            }
        ));
        let mut left = book(5, 8);
        left.remove(0);
        read_book(&mut live, left)?;
        live.client.wait("the next offer", |app| {
            named(app, button).is_some() && list_row(app, "market.offers.sell", 1).is_none()
        })?;
        live.client.button(ButtonState::Released)?;
        for _ in 0..3 {
            live.client.app.update();
        }
        // The next command is the new press, not the released one.
        live.client
            .click_scrolled("the offer that is left", |app| {
                list_row(app, "market.offers.sell", 0)
            })?;
        write(&mut live, QUANTITY, "2")?;
        press(&mut live, button)?;
        trade(
            &mut live,
            MarketRequest {
                offer: FROM_SELLER,
                amount: 2,
                ..intent(8)
            },
        )?;
        Ok(())
    })
}
