//! The entrance map of the house window, opened for several rows in the whole client.
use super::super::houses::Field;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    play::Outbox,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
};

/// The field with the number of the selected row.
const ROW: usize = 2;

fn row_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == ROW).then_some(entity))
}

/// The markers of the open map, in reading order of their text.
fn markers(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut markers: Vec<_> = world
        .query::<&Text>()
        .iter(world)
        .filter(|text| {
            // A marker is the sign, the row's label and, on a second line, the entrance.
            text.0.contains('\n') && (text.0.starts_with("◆ ") || text.0.starts_with("⌂ "))
        })
        .map(|text| text.0.clone())
        .collect();
    markers.sort();
    markers
}

/// `HouseManager::getHouseByName` (`houses.cpp`) and the house list of the map: the chosen house marks its own
/// entrance, and only the entrances of its floor are on the map.
#[test]
fn the_entrance_map_follows_the_row_that_the_player_chooses() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _: &Outbox| {
                let link = &owner.play.as_ref().ok_or("play")?.link;
                link.bevy_house_map_fixture();
                Ok(())
            })?;
            let held = [
                (KeyCode::ControlLeft, Key::Control),
                (KeyCode::ShiftLeft, Key::Shift),
            ];
            for (code, key) in held.clone() {
                client.key(code, key, ButtonState::Pressed)?;
            }
            client.type_text(&[(KeyCode::KeyH, "H")])?;
            for (code, key) in held {
                client.key(code, key, ButtonState::Released)?;
            }
            client.wait("the house window", |app| row_field(app).is_some())?;

            let mut expected = [
                (
                    "1",
                    vec!["◆ 1: Home\n100,110,7", "⌂ 2: Harbour Home\n120,130,7"],
                ),
                (
                    "2",
                    vec!["◆ 2: Harbour Home\n120,130,7", "⌂ 1: Home\n100,110,7"],
                ),
                ("3", vec!["◆ 3: Cellar Flat\n100,100,6"]),
            ];
            for (row, map) in &mut expected {
                map.sort_unstable();
                client.option_type("the row number", row_field, row)?;
                client.option_press("Show entrance map", |app| {
                    button_captioned(app, "Show entrance map")
                })?;
                client.wait("the entrance map", |app| !markers(app).is_empty())?;
                assert_eq!(markers(&mut client.app), *map, "{size:?}, row {row}");
                client.option_press("Close map", |app| button_captioned(app, "Close map"))?;
                client.wait("the closed map", |app| markers(app).is_empty())?;
            }
        }
        Ok(())
    })
}
