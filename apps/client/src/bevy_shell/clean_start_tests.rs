//! The first start of the packaged client: no preferences, no saved login.
use super::*;
use click_harness::{SIZES, TestResult, scenario};
use std::time::{Duration, Instant};

/// Whether the login button is on the screen, where a player could press it.
fn login_window(app: &mut App, [width, height]: [u32; 2]) -> bool {
    let world = app.world_mut();
    let dialog = world
        .query_filtered::<&Node, With<game_ui::LoginDialog>>()
        .iter(world)
        .any(|node| node.display != Display::None);
    let window = Rect::new(0., 0., width as f32, height as f32);
    dialog
        && world
            .query::<(
                &Name,
                &ComputedNode,
                &UiGlobalTransform,
                &InheritedVisibility,
            )>()
            .iter(world)
            .any(|(name, node, transform, visibility)| {
                name.as_str() == "login.primary"
                    && visibility.get()
                    && node.size().cmpgt(Vec2::ZERO).all()
                    && window.contains(transform.translation)
            })
}

#[test]
fn a_clean_profile_starts_into_the_login_window_and_stays_there() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let profile = tempfile::tempdir()?;
            let (options, screen) = Options::parse_startup([
                OsString::from("--ui-assets"),
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("installer/ui-assets")
                    .into(),
                "--preferences".into(),
                profile.path().join("preferences.json").into(),
                "--login-settings".into(),
                profile.path().join("login.json").into(),
            ])?;
            let owner = startup_owner(&options, screen)?;
            // As `run_host`, without a window and without the footer, which measures the way
            // to the real gateway.
            let plugins = render_settings::no_gui_plugins().disable::<bevy::log::LogPlugin>();
            let mut app = build_app(options, owner, plugins);
            login::install_chrome(&mut app);
            app.add_message::<bevy::winit::RawWinitWindowEvent>();
            let world = app.world_mut();
            world
                .query_filtered::<&mut Window, With<PrimaryWindow>>()
                .single_mut(world)?
                .resolution
                .set_physical_resolution(size[0], size[1]);
            app.finish();
            app.cleanup();

            let end = Instant::now() + Duration::from_secs(5);
            let mut frames = 0;
            // Three more frames than the first with the login window.
            while frames < 4 {
                app.update();
                if let Some(exit) = app.should_exit() {
                    return Err(format!("the client ended with {exit:?}").into());
                }
                let shown = login_window(&mut app, size);
                if frames > 0 {
                    assert!(shown, "the login window went away");
                }
                frames += u8::from(shown);
                if Instant::now() >= end && !shown {
                    return Err("no login window".into());
                }
                std::thread::yield_now();
            }
            let owner = app.world().non_send::<HostOwner>();
            assert_eq!(owner.phase, owner::Phase::Offline);
            assert!(owner.play.is_none());
            assert!(owner.login.form.alert().is_none());
        }
        Ok(())
    })
}
