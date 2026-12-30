//! A gift names the amount the player sees, also when the digits are still on their way.
use super::*;
use std::sync::{Arc, Mutex};

/// The transfer window with a recipient and a paste that has not arrived in the amount field.
fn pasting(live: &mut Live) -> TestResult<Entity> {
    let client = &mut live.client;
    client.click_scrolled("the Transfer coins button", action(Kind::Transfer))?;
    client.option_type("the recipient", field(RECIPIENT), "alice")?;
    live.reads("Amount to gift: 25", window)?;
    let world = live.client.app.world_mut();
    let field = world
        .query::<&Amount>()
        .iter(world)
        .next()
        .ok_or("amount of coins")?
        .field();
    let mut text = world.get_mut::<EditableText>(field).ok_or("editor")?;
    text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
        Mutex::new(None),
    )));
    live.client
        .click_scrolled("the Gift button", action(Kind::GiftControl(0)))?;
    for _ in 0..3 {
        live.client.app.update();
    }
    Ok(field)
}

#[test]
fn a_gift_waits_for_the_amount_that_is_being_pasted() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = store(size, 150)?;
            let field = pasting(&mut live)?;
            live.client
                .app
                .world_mut()
                .entity_mut(field)
                .insert(EditableText::new("100"));
            let (_, payload) = live.request(coin_transfer::COMMAND)?;
            assert_eq!(
                coin_transfer::decode(&payload).map_err(|error| format!("{error:?}"))?,
                coin_transfer::Request {
                    action: 1,
                    recipient: "alice".into(),
                    amount: 100,
                    ..Default::default()
                }
            );
        }
        Ok(())
    })
}
