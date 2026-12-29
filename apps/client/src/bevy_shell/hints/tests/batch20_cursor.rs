//! The cursor options, clicked in the Options window of the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use bevy::window::{CursorIcon, CursorOptions};

const INTERFACE: [&str; 2] = ["options.advanced", "options.page.Interface"];

/// Clicks the option, closes the window with OK and puts the pointer on the player's own tile.
fn turn(client: &mut Client, path: &[&str], name: &str) -> TestResult {
    client.open_options(path)?;
    client.option_click(name)?;
    client.close_options()?;
    let point = client.tile_pixel(oteryn_renderer::TileCoord::new(100, 100))?;
    client.click_world(point)?;
    client.app.update();
    Ok(())
}

fn icon(app: &mut App) -> Option<SystemCursorIcon> {
    let world = app.world_mut();
    world
        .query_filtered::<&CursorIcon, With<PrimaryWindow>>()
        .single(world)
        .ok()
        .and_then(CursorIcon::as_system)
        .copied()
}

#[test]
fn the_crosshair_shows_over_the_map_only_while_its_option_is_on() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            turn(&mut client, &INTERFACE, "interface.crosshair")?;
            assert_eq!(icon(&mut client.app), Some(SystemCursorIcon::Crosshair));
            // The window opens again on the page it was closed on.
            turn(&mut client, &[], "interface.crosshair")?;
            assert_eq!(icon(&mut client.app), Some(SystemCursorIcon::Default));
        }
        Ok(())
    })
}

/// Whether the client draws its own cursor and whether the window shows the system's.
fn cursors(app: &mut App) -> TestResult<(bool, bool)> {
    let world = app.world_mut();
    let own = world
        .query_filtered::<&Node, With<cursor::GameCursor>>()
        .single(world)?
        .display
        != Display::None;
    let system = world
        .query_filtered::<&CursorOptions, With<PrimaryWindow>>()
        .single(world)?
        .visible;
    Ok((own, system))
}

#[test]
fn the_system_cursor_option_changes_between_the_two_cursors() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            // The own cursor is on from the start, as in OTClient.
            turn(&mut client, &INTERFACE, "interface.system_cursor")?;
            assert_eq!(cursors(&mut client.app)?, (false, true), "{size:?}: on");
            turn(&mut client, &[], "interface.system_cursor")?;
            assert_eq!(cursors(&mut client.app)?, (true, false), "{size:?}: off");
        }
        Ok(())
    })
}
