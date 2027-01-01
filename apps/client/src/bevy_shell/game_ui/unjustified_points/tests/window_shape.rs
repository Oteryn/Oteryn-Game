//! The title bar of the window under the pointer: move, minimise, lock and open again.
use super::{batch11_points::toolbar_button, *};
use crate::bevy_shell::{
    click_harness::{Client, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::layout::SCREENS,
};
use bevy::input::ButtonState;
use frame::Tool;

const WINDOW: &str = "unjustified_points.window";

fn place(client: &mut Client) -> TestResult<Rect> {
    Ok(client.shown("the window", |app| named(app, WINDOW))?.1)
}

/// Drags the window by its title.
fn drag(client: &mut Client, by: Vec2) -> TestResult {
    let from = place(client)?.min + Vec2::new(90., 8.);
    client.move_to(from)?;
    client.button(ButtonState::Pressed)?;
    for step in 1..=4_u8 {
        client.move_to(from + by * f32::from(step) / 4.)?;
    }
    client.button(ButtonState::Released)
}

fn press(client: &mut Client, tool: Tool) -> TestResult {
    client.click("the button of the title", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Tool)>()
            .iter(world)
            .find_map(|(entity, found)| (*found == tool).then_some(entity))
    })
}

#[test]
fn the_window_keeps_its_place_and_shape_and_a_locked_one_does_not_move() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut client = Client::new(size, |owner, outbox| {
                owner.enter_character(Some([9; 16]));
                outbox.bevy_pvp_initialize();
                Ok(())
            })?;
            client.click("Unjustified Points", toolbar_button)?;
            let first = place(&mut client)?;
            let by = Vec2::new(200., 120.);
            drag(&mut client, by)?;
            let moved = place(&mut client)?;
            assert_eq!(moved.min - first.min, by);

            press(&mut client, Tool::Minimise)?;
            client.wait("the title alone", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<&Node, With<frame::Below>>()
                    .iter(world)
                    .all(|node| node.display == Display::None)
            })?;
            let folded = place(&mut client)?;
            assert_eq!((folded.min, folded.height()), (moved.min, frame::MINIMISED));

            press(&mut client, Tool::Lock)?;
            client.wait("the red line of a locked window", |app| {
                named(app, WINDOW)
                    .is_some_and(|window| app.world().get::<Outline>(window).is_some())
            })?;
            drag(&mut client, by)?;
            assert_eq!(place(&mut client)?, folded);

            client.click("Close", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<Control>>()
                    .iter(world)
                    .next()
            })?;
            client.wait("the closed window", |app| named(app, WINDOW).is_none())?;
            client.click("Unjustified Points", toolbar_button)?;
            assert_eq!(place(&mut client)?, folded);
            press(&mut client, Tool::Minimise)?;
            client.wait("the whole window", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<&Node, With<summary::Summary>>()
                    .iter(world)
                    .any(|node| node.display == Display::Flex)
            })?;
            assert_eq!(place(&mut client)?.min, moved.min);
        }
        Ok(())
    })
}
