//! Every button of the satellite map under the mouse, by what the drawn map shows afterwards.
use super::super::Action;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    ui::window_layout::WindowLayer,
};
use bevy::{prelude::*, ui::InteractionDisabled, ui_widgets::Activate};

fn found(app: &mut App, wanted: fn(&Action) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action).then_some(entity))
}

fn button(client: &mut Client, what: &str, wanted: fn(&Action) -> bool) -> TestResult {
    client.click(what, |app| found(app, wanted))
}

/// Presses the button without the pointer, as Enter does on the button with the focus.
fn activate(client: &mut Client, wanted: fn(&Action) -> bool) -> TestResult {
    let entity = found(&mut client.app, wanted).ok_or("no such button")?;
    client.app.world_mut().trigger(Activate { entity });
    Ok(())
}

fn disabled(client: &mut Client, wanted: fn(&Action) -> bool) -> TestResult<bool> {
    let entity = found(&mut client.app, wanted).ok_or("no such button")?;
    let world = client.app.world();
    Ok(world.get::<InteractionDisabled>(entity).is_some())
}

/// The node on the drawn map that carries this text.
fn drawn(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find_map(|(entity, text)| (text.0 == wanted).then_some(entity))
}

/// How far to the right of the player the window draws the mark of the next tile, less the
/// width of the mark's icon.
fn mark_offset(client: &mut Client) -> TestResult<f32> {
    let (_, player) = client.shown("the player's sign", |app| drawn(app, "@"))?;
    let (_, mark) = client.shown("the mark", |app| {
        let text = drawn(app, "Blue marker")?;
        app.world().get::<ChildOf>(text).map(ChildOf::parent)
    })?;
    Ok(mark.min.x - player.min.x)
}

/// The floor of the title, and whether the map shows the player and the mark.
fn floor(client: &mut Client, floor: i16, own: bool) -> TestResult {
    let title = format!("Satellite — floor {floor} — Alt+arrows pan");
    client.wait(&title, |app| {
        drawn(app, &title).is_some()
            && drawn(app, "@").is_some() == own
            && drawn(app, "Blue marker").is_some() == own
    })
}

fn window(app: &mut App) -> bool {
    let world = app.world_mut();
    world
        .query::<&WindowLayer>()
        .iter(world)
        .any(|layer| layer.0 == "satellite_map")
}

/// The map has no button for the player's place: opening it again returns there.
#[test]
fn each_button_changes_the_drawn_map_and_a_new_map_is_at_the_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| {
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.bevy_minimap_colours_fixture();
                Ok(())
            })?;
            client.press_chord("Ctrl+Alt+Z")?;
            floor(&mut client, 7, true)?;
            let tile = mark_offset(&mut client)?;
            assert!(tile > 0., "the mark is beside the player");
            let same = |client: &mut Client, share: f32| -> TestResult {
                let now = mark_offset(client)?;
                // Both places are whole pixels.
                assert!(
                    (now - tile * share).abs() <= share,
                    "{now} is not {share} x {tile}"
                );
                Ok(())
            };
            button(&mut client, "+", |action| matches!(action, Action::In))?;
            same(&mut client, 2.)?;
            button(&mut client, "+", |action| matches!(action, Action::In))?;
            same(&mut client, 4.)?;
            button(&mut client, "-", |action| matches!(action, Action::Out))?;
            same(&mut client, 2.)?;

            button(&mut client, "Floor up", |action| {
                matches!(action, Action::Up)
            })?;
            floor(&mut client, 6, false)?;
            button(&mut client, "Floor down", |action| {
                matches!(action, Action::Down)
            })?;
            floor(&mut client, 7, true)?;
            button(&mut client, "Floor down", |action| {
                matches!(action, Action::Down)
            })?;
            floor(&mut client, 8, false)?;

            button(&mut client, "Close", |action| {
                matches!(action, Action::Close)
            })?;
            client.wait("the closed map", |app| !window(app))?;
            client.press_chord("Ctrl+Alt+Z")?;
            floor(&mut client, 7, true)?;
            same(&mut client, 1.)?;
        }
        Ok(())
    })
}

#[test]
fn a_button_works_without_the_pointer_and_is_disabled_at_the_end() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.bevy_minimap_colours_fixture();
            Ok(())
        })?;
        let up: fn(&Action) -> bool = |action| matches!(action, Action::Up);
        let down: fn(&Action) -> bool = |action| matches!(action, Action::Down);
        client.press_chord("Ctrl+Alt+Z")?;
        floor(&mut client, 7, true)?;
        assert!(!disabled(&mut client, up)? && !disabled(&mut client, down)?);
        for deeper in 8..=15 {
            activate(&mut client, down)?;
            floor(&mut client, deeper, false)?;
        }
        assert!(disabled(&mut client, down)?, "no floor is below the last");
        assert!(!disabled(&mut client, up)?);
        for higher in (0..15).rev() {
            activate(&mut client, up)?;
            floor(&mut client, higher, higher == 7)?;
        }
        assert!(disabled(&mut client, up)?, "no floor is above the first");
        assert!(!disabled(&mut client, down)?);

        let inward: fn(&Action) -> bool = |action| matches!(action, Action::In);
        let outward: fn(&Action) -> bool = |action| matches!(action, Action::Out);
        for (wanted, other) in [(inward, outward), (outward, inward)] {
            // Four doublings lead from the smallest tile to the largest.
            for _ in 0..4 {
                activate(&mut client, wanted)?;
                client.app.update();
            }
            client.app.update();
            assert!(disabled(&mut client, wanted)?);
            assert!(!disabled(&mut client, other)?);
        }
        Ok(())
    })
}
