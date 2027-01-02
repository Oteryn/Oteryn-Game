//! Rows 162 and 163: the Graphics frame-rate limit and FPS indicator reach the Bevy pacer.
use super::*;
use crate::bevy_shell::frame_pacing::{Indicator, pace};
use bevy::ui_widgets::{Activate, ValueChange};
use std::time::{Duration, Instant};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn graphics_frame_limit_and_fps_indicator_apply_and_pace_frames() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-frames.json");
    let result = (|| -> TestResult {
        let mut app = super::tests::app(Page::Graphics, Some(path.clone()))?;
        let slider = app
            .world_mut()
            .spawn(Control::Number("graphics.frame_limit"))
            .observe(slide)
            .id();
        app.world_mut().trigger(ValueChange {
            source: slider,
            value: 10.0f32,
            is_final: true,
        });
        let check = app
            .world_mut()
            .spawn(Control::Check("graphics.show_fps"))
            .observe(toggle)
            .id();
        app.world_mut().trigger(ValueChange {
            source: check,
            value: true,
            is_final: true,
        });
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner
                .settings
                .preferences
                .render_performance()
                .foreground_fps,
            0
        );
        let apply = app.world_mut().spawn(Control::Apply).observe(activate).id();
        app.world_mut().trigger(Activate { entity: apply });

        let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
        let performance = stored.render_performance();
        assert_eq!(performance.foreground_fps, 10);
        assert!(performance.show_fps);
        assert_eq!(stored.frames.foreground, 10);
        assert_eq!(stored.performance.foreground_fps, 10);

        let indicator = app
            .world_mut()
            .spawn((
                Indicator,
                Text::default(),
                Node {
                    display: Display::None,
                    ..default()
                },
            ))
            .id();
        app.init_non_send::<crate::play::PerformancePacer>()
            .add_systems(Update, pace);
        // Ten frames a second: the second frame waits out the first one's 100 ms interval. The
        // clock starts before the first frame, so a pause between them on a busy machine counts.
        let started = Instant::now();
        app.update();
        app.update();
        assert!(started.elapsed() >= Duration::from_millis(95));
        let text = app.world().get::<Text>(indicator).ok_or("indicator text")?;
        assert!(text.0.starts_with("FPS: "), "indicator: {}", text.0);
        let node = app.world().get::<Node>(indicator).ok_or("indicator node")?;
        assert_eq!(node.display, Display::Flex);
        Ok(())
    })();
    fixture.close()?;
    result
}

#[test]
fn toggling_foreground_limit_restores_selected_rate() -> TestResult {
    let mut app = super::tests::app(Page::Graphics, None)?;
    let slider = app
        .world_mut()
        .spawn(Control::Number("graphics.frame_limit"))
        .observe(slide)
        .id();
    app.world_mut().trigger(ValueChange {
        source: slider,
        value: 37.0f32,
        is_final: true,
    });
    let check = app
        .world_mut()
        .spawn(Control::Check("graphics.limit_enabled"))
        .observe(toggle)
        .id();
    let apply = app.world_mut().spawn(Control::Apply).observe(activate).id();
    for (enabled, expected) in [(false, 0), (true, 37)] {
        app.world_mut().trigger(ValueChange {
            source: check,
            value: enabled,
            is_final: true,
        });
        app.world_mut().trigger(Activate { entity: apply });
        let settings = &app.world().non_send::<HostOwner>().settings.preferences;
        assert_eq!(settings.render_performance().foreground_fps, expected);
    }
    Ok(())
}

#[test]
fn even_scaling_applies_to_scene_tile_size() -> TestResult {
    let mut app = super::tests::app(Page::Graphics, None)?;
    let check = app
        .world_mut()
        .spawn(Control::Check("graphics.even_scaling"))
        .observe(toggle)
        .id();
    // The map fits its place until the player picks a size for it.
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .graphics
        .fit_viewport = false;
    app.world_mut().trigger(ValueChange {
        source: check,
        value: true,
        is_final: true,
    });
    let apply = app.world_mut().spawn(Control::Apply).observe(activate).id();
    app.world_mut().trigger(Activate { entity: apply });
    let settings = &app.world().non_send::<HostOwner>().settings.preferences;
    assert_eq!(settings.graphics.tile_pixels(180, [4096; 2]), 64);
    Ok(())
}

#[test]
fn fullscreen_monitor_selection_reaches_the_window() -> TestResult {
    let mut app = super::tests::app(Page::Graphics, None)?;
    let monitor = app
        .world_mut()
        .spawn(Control::Number("graphics.monitor"))
        .observe(slide)
        .id();
    app.world_mut().trigger(ValueChange {
        source: monitor,
        value: 2.0f32,
        is_final: true,
    });
    let fullscreen = app
        .world_mut()
        .spawn(Control::Check("graphics.fullscreen"))
        .observe(toggle)
        .id();
    app.world_mut().trigger(ValueChange {
        source: fullscreen,
        value: true,
        is_final: true,
    });
    let apply = app.world_mut().spawn(Control::Apply).observe(activate).id();
    app.world_mut().trigger(Activate { entity: apply });
    let mut window = Window::default();
    crate::bevy_shell::render_settings::apply_window(
        &app.world().non_send::<HostOwner>().settings.preferences,
        &mut window,
    );
    assert_eq!(
        window.mode,
        bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Index(1))
    );
    Ok(())
}

#[test]
fn graphics_selectors_apply_supported_backend_and_sampling_mode() -> TestResult {
    let mut app = super::tests::app(Page::Graphics, None)?;
    for id in ["graphics.engine", "graphics.antialiasing"] {
        let choice = app
            .world_mut()
            .spawn(Control::Select(id, 1))
            .observe(activate)
            .id();
        app.world_mut().trigger(Activate { entity: choice });
    }
    let apply = app.world_mut().spawn(Control::Apply).observe(activate).id();
    app.world_mut().trigger(Activate { entity: apply });
    let graphics = app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .graphics;
    assert_eq!(graphics.engine, oteryn_renderer::GraphicsEngine::Vulkan);
    assert_eq!(graphics.antialiasing.samples(), 4);
    Ok(())
}

#[test]
fn ok_closes_options_after_an_engine_change_or_a_new_impact_record() -> TestResult {
    for new_record in [false, true] {
        let mut app = super::tests::app(Page::Graphics, None)?;
        if new_record {
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .settings
                .preferences
                .impact_records = [7, 0];
        } else {
            let choice = app
                .world_mut()
                .spawn(Control::Select("graphics.engine", 1))
                .observe(activate)
                .id();
            app.world_mut().trigger(Activate { entity: choice });
        }
        let ok = app.world_mut().spawn(Control::Ok).observe(activate).id();
        app.world_mut().trigger(Activate { entity: ok });
        let owner = app.world().non_send::<HostOwner>();
        assert!(!owner.settings.open, "new_record {new_record}");
        assert!(owner.preferences_draft().is_none());
        if new_record {
            assert_eq!(owner.settings.preferences.impact_records, [7, 0]);
        } else {
            assert_eq!(
                owner.settings.preferences.miscellaneous.startup_engine,
                Some(oteryn_renderer::GraphicsEngine::Vulkan)
            );
        }
    }
    Ok(())
}

#[test]
fn windowed_monitor_choice_centres_once_and_preserves_manual_moves() -> TestResult {
    use bevy::window::{MonitorSelection, PrimaryWindow, WindowPosition};
    let mut app = App::new();
    let mut owner = HostOwner::new(None)?;
    owner.settings.preferences.graphics.fullscreen = false;
    owner.settings.preferences.graphics.monitor = 2;
    app.insert_non_send(owner)
        .init_resource::<UiScale>()
        .add_systems(Update, crate::bevy_shell::project_window);
    let entity = app
        .world_mut()
        .spawn((PrimaryWindow, Window::default()))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<Window>(entity).ok_or("window")?.position,
        WindowPosition::Centered(MonitorSelection::Index(1))
    );
    let moved = WindowPosition::At(IVec2::new(123, 456));
    app.world_mut()
        .get_mut::<Window>(entity)
        .ok_or("window")?
        .position = moved;
    app.update();
    assert_eq!(
        app.world().get::<Window>(entity).ok_or("window")?.position,
        moved
    );
    Ok(())
}

#[test]
fn the_window_title_names_the_character_that_plays() -> TestResult {
    let mut app = App::new();
    app.insert_non_send(HostOwner::new(None)?)
        .init_resource::<UiScale>()
        .add_systems(Update, crate::bevy_shell::project_window);
    let window = app
        .world_mut()
        .spawn((bevy::window::PrimaryWindow, Window::default()))
        .id();
    app.update();
    let title = |app: &App| app.world().get::<Window>(window).map(|w| w.title.clone());
    assert_eq!(title(&app).as_deref(), Some("Oteryn"));
    let (link, _commands, _events) = crate::play::play_channel();
    link.party_own_character("Ari");
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    app.world_mut().non_send_mut::<HostOwner>().play =
        Some(crate::bevy_shell::owner::ActivePlay { view, link });
    app.update();
    assert_eq!(title(&app).as_deref(), Some("Oteryn - Ari"));
    Ok(())
}

#[test]
fn applying_graphics_reconfigures_camera_and_present_mode() -> TestResult {
    use bevy::window::{PresentMode, PrimaryWindow};
    let mut app = super::tests::app(Page::Graphics, None)?;
    app.init_resource::<UiScale>()
        .add_systems(Update, crate::bevy_shell::render_settings::project_window);
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    let camera = app.world_mut().spawn((Camera2d, Msaa::Off)).id();
    // The map is composed as a picture; smoothing would draw lines between its tiles.
    let picture = bevy::camera::RenderTarget::Image(Handle::<Image>::default().into());
    let picture = app
        .world_mut()
        .spawn((Camera2d, picture, Msaa::Sample4))
        .id();
    for (enabled, samples, mode) in [
        (true, Msaa::Sample4, PresentMode::AutoNoVsync),
        (false, Msaa::Off, PresentMode::AutoVsync),
    ] {
        let choice = app
            .world_mut()
            .spawn(Control::Select(
                "graphics.antialiasing",
                usize::from(enabled),
            ))
            .observe(activate)
            .id();
        app.world_mut().trigger(Activate { entity: choice });
        let check = app
            .world_mut()
            .spawn(Control::Check("graphics.vsync"))
            .observe(toggle)
            .id();
        app.world_mut().trigger(ValueChange {
            source: check,
            value: !enabled,
            is_final: true,
        });
        let apply = app.world_mut().spawn(Control::Apply).observe(activate).id();
        app.world_mut().trigger(Activate { entity: apply });
        app.update();
        assert_eq!(app.world().get::<Msaa>(camera), Some(&samples));
        assert_eq!(app.world().get::<Msaa>(picture), Some(&Msaa::Off));
        assert_eq!(
            app.world()
                .get::<Window>(window)
                .ok_or("window")?
                .present_mode,
            mode
        );
    }
    Ok(())
}
