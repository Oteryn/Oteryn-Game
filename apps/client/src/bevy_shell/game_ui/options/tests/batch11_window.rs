//! The window mode, chosen with the pointer in the whole client.
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use bevy::{
    prelude::*,
    window::{MonitorSelection, PrimaryWindow, WindowMode},
};

fn mode(app: &mut App) -> Option<WindowMode> {
    let world = app.world_mut();
    world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
        .ok()
        .map(|window| window.mode)
}

/// OTClient's `fullscreen` option calls `g_window.setFullscreen` with its value.
#[test]
fn the_fullscreen_switch_changes_the_window_and_brings_it_back() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        assert_eq!(mode(&mut client.app), Some(WindowMode::Windowed));
        client.open_options(&["options.advanced", "options.page.Graphics"])?;
        for wanted in [
            WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            WindowMode::Windowed,
        ] {
            client.option_click("graphics.fullscreen")?;
            client.option_click("options.apply")?;
            client.wait("the chosen window mode", |app| mode(app) == Some(wanted))?;
        }
        Ok(())
    })
}
