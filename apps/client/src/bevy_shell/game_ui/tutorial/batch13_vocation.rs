//! The vocation the player picks in the tutorial, on a real session.
use super::Choice;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::prelude::*;
use oteryn_session::tutorial_vocation::{COMMAND_TYPE_TUTORIAL_VOCATION, Observation};

/// The world and the choice of a vocation in the tutorial.
const CAPABILITIES: [u32; 2] = [6, 504];
/// The knight's card is the first one.
const KNIGHT: u8 = 1;

fn cards(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&Choice>().iter(world).count()
}

#[test]
fn a_vocation_is_chosen_only_after_the_player_confirms_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &CAPABILITIES, &[])?;
            live.server
                .command(1, COMMAND_TYPE_TUTORIAL_VOCATION, &[])?;
            let offer = Observation {
                offered: true,
                chosen: 0,
            };
            live.server.accept(1, &offer.encode().ok_or("offer")?)?;
            live.client.wait("the five cards", |app| cards(app) == 5)?;

            // Another card first: a change of mind sends nothing either.
            for card in ["Select Druid", "Select Knight"] {
                live.client.click(card, |app| button_captioned(app, card))?;
            }
            live.client.click("Confirm Knight", |app| {
                button_captioned(app, "Confirm Knight")
            })?;
            // The second command of the session: no choice went out before the confirmation.
            live.server
                .command(2, COMMAND_TYPE_TUTORIAL_VOCATION, &[KNIGHT])?;
            let chosen = Observation {
                offered: false,
                chosen: KNIGHT,
            };
            live.server.accept(2, &chosen.encode().ok_or("choice")?)?;
            live.client.wait("the cards gone", |app| cards(app) == 0)?;
        }
        Ok(())
    })
}
