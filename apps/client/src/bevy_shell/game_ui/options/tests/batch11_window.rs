//! The window mode, chosen with the pointer in the whole client.
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::PlayerKey, scenario},
    owner::HostOwner,
};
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

/// `@onEnter` of `client_options/options.otui` saves the options and closes the window, also after
/// a click on a switch.
#[test]
fn enter_saves_the_options_and_closes_the_window() -> TestResult {
    scenario(|| {
        for key in [PlayerKey::ENTER, PlayerKey::KEYPAD_ENTER] {
            let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
            client.open_options(&["options.advanced", "options.page.Graphics"])?;
            client.option_click("graphics.fullscreen")?;
            client.player_key(key)?;
            client.wait("the Options window closed", |app| {
                !app.world().non_send::<HostOwner>().modal_active()
            })?;
            let owner = client.app.world().non_send::<HostOwner>();
            assert!(owner.settings.preferences.graphics.fullscreen);
        }
        Ok(())
    })
}
