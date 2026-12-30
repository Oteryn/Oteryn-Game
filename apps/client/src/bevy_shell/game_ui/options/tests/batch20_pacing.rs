//! Vertical synchronisation and the frame limit of a window in the background.
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    owner::HostOwner,
};
use bevy::{
    prelude::*,
    window::{PresentMode, PrimaryWindow},
};
use std::time::{Duration, Instant};

const GRAPHICS: [&str; 2] = ["options.advanced", "options.page.Graphics"];

fn window(app: &mut App) -> TestResult<Mut<'_, Window>> {
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)?;
    Ok(world.get_mut::<Window>(window).ok_or("window")?)
}

#[test]
fn the_background_limit_paces_the_client_once_its_window_loses_the_focus() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.open_options(&GRAPHICS)?;
        // Half of the slider's length is more than any default, so the limit ends at 1 frame.
        client.option_slide("graphics.background_limit", 0.5)?;
        client.close_options()?;
        let owner = client.app.world().non_send::<HostOwner>();
        let limits = owner.settings.preferences.render_performance();
        assert_eq!(limits.background_fps, 1);
        assert_ne!(limits.foreground_fps, 1);

        window(&mut client.app)?.focused = false;
        let start = Instant::now();
        for _ in 0..3 {
            client.app.update();
        }
        // Two whole intervals of one second lie between the three frames.
        assert!(start.elapsed() >= Duration::from_secs(2));
        Ok(())
    })
}

/// `client_options/data_options.lua` hands the option to `g_window.setVerticalSync`.
#[test]
fn the_vsync_option_changes_how_the_window_presents_its_frames() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let mut path = &GRAPHICS[..];
            for mode in [PresentMode::AutoNoVsync, PresentMode::AutoVsync] {
                client.open_options(path)?;
                client.option_click("graphics.vsync")?;
                client.close_options()?;
                assert_eq!(window(&mut client.app)?.present_mode, mode, "{size:?}");
                // The window opens again on the page it was closed on.
                path = &[];
            }
        }
        Ok(())
    })
}
