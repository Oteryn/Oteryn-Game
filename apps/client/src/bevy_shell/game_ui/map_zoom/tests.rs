use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use crate::{bevy_shell::game_ui::GameRegions, combat_input::PlayCommand, scene::SceneSize};
use bevy::input::keyboard::Key;
use oteryn_renderer::TileCoord;

fn scale(client: &Client) -> u16 {
    client
        .app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .ui_scale
}

fn press(client: &mut Client, key: KeyCode, letter: &str) -> TestResult {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(key, Key::Character(letter.into()), state)?;
    }
    Ok(())
}

#[test]
fn control_with_plus_and_minus_zooms_the_map() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            let graphics = &mut owner.settings.preferences.graphics;
            graphics.integer_scaling = true;
            // A map that fills its place has no percentage to begin with.
            graphics.fit_viewport = false;
            Ok(())
        })?;
        assert_eq!(scale(&client), 100);
        press(&mut client, KeyCode::Equal, "=")?;
        assert_eq!(scale(&client), 100, "the key alone zooms");
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
        press(&mut client, KeyCode::Equal, "=")?;
        assert_eq!(scale(&client), 122);
        press(&mut client, KeyCode::Minus, "-")?;
        assert_eq!(scale(&client), 100);
        press(&mut client, KeyCode::Minus, "-")?;
        assert_eq!(scale(&client), 85);
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
        press(&mut client, KeyCode::Minus, "-")?;
        assert_eq!(scale(&client), 85);
        Ok(())
    })
}

const PLAYER: TileCoord = TileCoord::new(100, 100);

/// The saved percentage and the columns and rows on the map.
fn zoom(client: &mut Client) -> TestResult<(u16, [u32; 2])> {
    // The settings reach the map within a few frames.
    for _ in 0..3 {
        client.app.update();
    }
    let owner = client.app.world().non_send::<HostOwner>();
    let SceneSize { columns, rows } = owner.play.as_ref().ok_or("play")?.view.scene().size();
    Ok((scale(client), [columns, rows]))
}

fn wheel_over_map(client: &mut Client, notch: f32) -> TestResult {
    client.wheel_over("the map", map, notch)
}

fn map(app: &mut App) -> Option<Entity> {
    Some(app.world().resource::<GameRegions>().world)
}

fn control(client: &mut Client, state: ButtonState) -> TestResult {
    client.key(KeyCode::ControlLeft, Key::Control, state)
}

fn fitted(owner: &mut HostOwner) {
    let graphics = &mut owner.settings.preferences.graphics;
    graphics.fit_viewport = true;
    graphics.integer_scaling = false;
    graphics.even_scaling = false;
}

#[test]
fn control_with_the_wheel_shows_fewer_tiles_and_then_more_of_them() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            fitted(owner);
            Ok(())
        })?;
        let far = (100, [15, 11]);
        let near = (157, [9, 7]);
        assert_eq!(zoom(&mut client)?, far);
        for notch in [1., -1.] {
            wheel_over_map(&mut client, notch)?;
            assert_eq!(zoom(&mut client)?, far, "the wheel alone zooms");
        }
        control(&mut client, ButtonState::Pressed)?;
        for (notch, expected) in [
            (1., (122, [13, 9])),
            (1., near),
            (1., near),
            (-1., (122, [13, 9])),
            (-1., far),
            (-1., (85, [17, 13])),
            (-1., (73, [21, 15])),
            (-1., (65, [23, 17])),
            (-1., (58, [25, 19])),
            (-1., (52, [29, 21])),
            (-1., (48, [31, 23])),
            (-1., (44, [35, 25])),
            (-1., (41, [37, 27])),
            (-1., (41, [37, 27])),
            (1., (44, [35, 25])),
            (1., (48, [31, 23])),
            (1., (52, [29, 21])),
            (1., (58, [25, 19])),
            (1., (65, [23, 17])),
            (1., (73, [21, 15])),
            (1., (85, [17, 13])),
            (1., far),
        ] {
            wheel_over_map(&mut client, notch)?;
            assert_eq!(zoom(&mut client)?, expected, "after {notch}");
        }
        // The keys take the same steps.
        press(&mut client, KeyCode::Equal, "=")?;
        assert_eq!(zoom(&mut client)?, (122, [13, 9]));
        control(&mut client, ButtonState::Released)
    })
}

#[test]
fn control_with_the_wheel_over_a_panel_or_under_a_dialog_leaves_the_map() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            fitted(owner);
            Ok(())
        })?;
        let far = (100, [15, 11]);
        control(&mut client, ButtonState::Pressed)?;
        for panel in ["the minimap", "the chat"] {
            let find = |app: &mut App| {
                let regions = app.world().resource::<GameRegions>();
                Some(if panel == "the chat" {
                    regions.chat
                } else {
                    regions.minimap
                })
            };
            client.wheel_over(panel, find, 1.)?;
            assert_eq!(zoom(&mut client)?, far, "over {panel}");
        }
        control(&mut client, ButtonState::Released)?;
        client.open_options(&[])?;
        control(&mut client, ButtonState::Pressed)?;
        wheel_over_map(&mut client, 1.)?;
        assert_eq!(zoom(&mut client)?, far, "under the options");
        control(&mut client, ButtonState::Released)
    })
}

#[test]
fn a_click_walks_to_the_tile_that_is_drawn_there_at_every_zoom() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            fitted(owner);
            outbox.bevy_target_walk_selected();
            Ok(())
        })?;
        let goal = TileCoord::new(103, 102);
        let mut steps = Vec::new();
        for percent in [100, 122, 157] {
            assert_eq!(zoom(&mut client)?.0, percent);
            let point = client.tile_pixel(goal)?;
            client.click_world(point)?;
            let walked = client.command("walk", |command| match command {
                PlayCommand::TargetWalk(goal) => Some(goal),
                _ => None,
            })?;
            assert_eq!((walked.x, walked.y), (goal.x, goal.y), "{percent} percent");
            // The player never moves here; see `regions/resize_tests.rs`.
            client.outbox.bevy_target_walk_no_path();
            // The player stays in the middle and the tiles around grow.
            let (_, region) = client.shown("the map", map)?;
            let player = client.tile_pixel(PLAYER)?;
            let step = (point.x - player.x) / 3.;
            let off = (player - region.center()).abs().max_element();
            assert!(off <= step * 0.6, "the player is {off} off the middle");
            steps.push(step);
            control(&mut client, ButtonState::Pressed)?;
            wheel_over_map(&mut client, 1.)?;
            control(&mut client, ButtonState::Released)?;
        }
        assert!(
            steps.is_sorted_by(|a, b| *a + 2. < *b),
            "the tiles do not grow: {steps:?}"
        );
        Ok(())
    })
}

/// The tiles between the live ones and the edge of the map: there is no target and no walk.
#[test]
fn a_click_in_the_fog_does_nothing_and_one_beside_it_still_walks() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            fitted(owner);
            outbox.bevy_target_walk_selected();
            Ok(())
        })?;
        let goal = TileCoord::new(103, 102);
        for percent in [85, 58, 41] {
            control(&mut client, ButtonState::Pressed)?;
            for _ in 0..10 {
                if zoom(&mut client)?.0 == percent {
                    break;
                }
                wheel_over_map(&mut client, -1.)?;
            }
            control(&mut client, ButtonState::Released)?;
            assert_eq!(zoom(&mut client)?.0, percent);
            let player = client.tile_pixel(PLAYER)?;
            let point = client.tile_pixel(goal)?;
            let side = (point.x - player.x) / 3.;
            // The first tiles past the live ones on each side.
            for beyond in [
                Vec2::new(8., 0.),
                Vec2::new(-8., 0.),
                Vec2::new(0., 6.),
                Vec2::new(0., -6.),
            ] {
                client.click_world((player + beyond * side).round())?;
                for _ in 0..3 {
                    client.app.update();
                }
                while let Ok(command) = client.commands.try_recv() {
                    assert!(
                        !matches!(command, PlayCommand::TargetWalk(_) | PlayCommand::Combat(_)),
                        "{percent} percent, {beyond} tiles away: {command:?}"
                    );
                }
            }
            client.click_world(point)?;
            let walked = client.command("walk", |command| match command {
                PlayCommand::TargetWalk(goal) => Some(goal),
                _ => None,
            })?;
            assert_eq!((walked.x, walked.y), (goal.x, goal.y), "{percent} percent");
            client.outbox.bevy_target_walk_no_path();
        }
        Ok(())
    })
}
