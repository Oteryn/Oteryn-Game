//! The Blessings key shows the panel of the inventory widget, and the widget's button closes it.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::{
        art::ArtSlot,
        live_client_tests::{
            batch17_script::{Answer, Played},
            layout::place,
        },
    },
};
use bevy::prelude::*;

const HISTORY: &str = "blessings.history.toggle";

fn shown(app: &mut App) -> bool {
    named(app, HISTORY).is_some_and(|button| {
        app.world()
            .get::<InheritedVisibility>(button)
            .is_some_and(|seen| seen.get())
            && place(app.world(), button).is_some_and(|place| place.width() > 0.)
    })
}

#[test]
fn the_blessings_key_shows_the_panel_and_the_button_closes_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played =
                Played::new(size, &[6, 199], &[], |_, _| Ok(Answer::reject(Vec::new())))?;
            let client = &mut played.client;
            assert!(!shown(&mut client.app));
            client.press_chord("CTRL+ALT+SHIFT+F12")?;
            client.wait("the blessings of the key", shown)?;
            client.click("the Blessings button", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &ArtSlot)>()
                    .iter(world)
                    .find_map(|(entity, art)| (art.key == "inventory-blessings").then_some(entity))
            })?;
            client.wait("the closed blessings", |app| !shown(app))?;
        }
        Ok(())
    })
}
