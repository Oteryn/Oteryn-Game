//! Explicit native qualification fixture; never compiled into the shipped client.
mod panels;
use crate::bevy_shell::{
    self,
    owner::{ActivePlay, HostOwner, Phase},
};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Resource)]
struct Capture {
    path: PathBuf,
    started: Instant,
    requested: bool,
    result: Option<Result<(), String>>,
    expected_panel_text: Option<&'static str>,
}
#[test]
fn native_game_shell_renders_retained_owners() -> Result<(), Box<dyn std::error::Error>> {
    let Some(assets) = std::env::var_os("OTERYN_BEVY_NATIVE_FIXTURE_ASSETS") else {
        return Ok(());
    };
    // Use the requested filename within an owned directory and report its full path.
    let output = std::env::var_os("OTERYN_BEVY_NATIVE_FIXTURE_OUTPUT")
        .ok_or("native fixture output path missing")?;
    let fixture = crate::play::screenshot::TestDir::new()?;
    let output = PathBuf::from(output);
    let path = fixture.join(
        output
            .file_name()
            .ok_or("native fixture output filename missing")?,
    );
    let mut owner = HostOwner::new(Some(path.with_extension("preferences.json")))?;
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.set_preference_character([7; 16]);
    view.use_shared_frontend();
    light_the_player(&mut view)?;
    let (link, _commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        oteryn_session::ChatRoomSet::default(),
        Vec::new(),
    );
    outbox.bevy_hud_fixture(
        &[],
        Some(oteryn_session::ActorVitals {
            health: 42,
            max_health: 100,
            mana: 10,
            max_mana: 20,
            ..default()
        }),
    );
    outbox.bevy_hud_skills_fixture()?;
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: 99.try_into()?,
                item_definition_ref: std::num::NonZeroU32::MIN,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            }),
            entries: vec![oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: 7.try_into()?,
                item_definition_ref: 3.try_into()?,
                count: 3.try_into()?,
                sub_type: 0,
            }],
            equipment: vec![],
        }),
        Some(Default::default()),
        true,
        true,
    );
    let expected_panel_text = panels::configure(&link, &outbox)?;
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let dir = std::env::temp_dir().join(format!("native-layout-{}", std::process::id()));
    let mut layout = crate::window_layout::WindowLayout::default();
    layout.record("window.logical", [40, 80, 1200, 700])?;
    layout.save(&dir.join("client-window-layout.json"))?;
    let options = bevy_shell::Options {
        ui_assets: PathBuf::from(assets),
        preferences: Some(dir.join("preferences.json")),
        login_settings: None,
        ui_audit: None,
        smoke: false,
        no_gui: false,
    };
    let mut app = bevy_shell::build_app(options, owner, DefaultPlugins.build());
    // A restored window layout, then a resize to the usual size.
    {
        let mut windows = app
            .world_mut()
            .query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>();
        let mut window = windows.single_mut(app.world_mut())?;
        assert_eq!(window.size(), Vec2::new(1200., 700.));
        assert_eq!(
            window.position,
            bevy::window::WindowPosition::At(IVec2::new(40, 80))
        );
        window.resolution.set(1280., 720.);
    }
    app.insert_resource(Capture {
        path: path.clone(),
        started: Instant::now(),
        requested: false,
        result: None,
        expected_panel_text,
    })
    .add_systems(PostUpdate, capture.after(bevy::ui::UiSystems::PostLayout));
    let result = app.run();
    if !matches!(result, AppExit::Success) {
        return Err("native game shell failed".into());
    }
    // The screenshot observer writes before sending AppExit. A native timeout never creates it.
    std::fs::remove_dir_all(dir)?;
    if !path.is_file() {
        return Err("native game shell capture missing".into());
    }
    fixture.keep();
    println!("Native fixture capture saved to {}", path.display());
    Ok(())
}
/// Night with a torch: the map takes the lit mesh path and the player is a red square on it.
fn light_the_player(view: &mut crate::play::PlayView) -> Result<(), Box<dyn std::error::Error>> {
    let identity = [3; 16];
    view.set_own_identity(identity);
    view.apply_pushed(&crate::play::Pushed {
        world_clock: Some(oteryn_session::world_clock::WorldClock {
            tibian_minute: 0,
            light_level: 0,
            light_color: 215,
        }),
        appearances: Some(vec![oteryn_session::VisibleAppearance {
            entity: oteryn_session::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: oteryn_session::EntityKind::Player,
                entity: oteryn_session::EntityRef {
                    identity,
                    generation: 1,
                },
                position: oteryn_session::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
                detail: oteryn_session::EntityDetail::Actor {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            },
            look: None,
            light: Some((7, 215)),
            forge_stacks: None,
        }]),
        ..default()
    })?;
    Ok(())
}
/// The picture must show the map itself, not only the interface around it: the lit player in
/// the middle and the grey frame beside the letterboxed map.
fn shows_the_map(
    pixel: impl Fn(UVec2) -> Option<[u8; 4]>,
    viewport: super::viewport::WorldViewport,
    scene: UVec2,
) -> bool {
    let centre = viewport.origin + viewport.size / 2;
    let player = (0..32)
        .flat_map(|y| (0..32).map(move |x| UVec2::new(x, y)))
        .filter_map(|at| pixel(centre + at - UVec2::splat(16)))
        .filter(|[red, green, blue, _]| *red > 100 && *green < red / 2 && *blue < red / 2)
        .count();
    let border = viewport.scene_offset(scene).max(Vec2::ZERO).as_uvec2();
    let beside = if border.x >= 4 {
        Some(UVec2::new(border.x / 2, viewport.size.y * 3 / 4))
    } else {
        (border.y >= 4).then(|| UVec2::new(viewport.size.x / 4, border.y / 2))
    };
    let framed = beside.is_none_or(|at| {
        pixel(viewport.origin + at).is_some_and(|[red, green, blue, alpha]| {
            red > 20 && red.abs_diff(green) < 3 && green.abs_diff(blue) < 3 && alpha == 255
        })
    });
    if player < 20 || !framed {
        eprintln!("map not visible: player pixels {player}, frame {framed}, border {border}");
    }
    player >= 20 && framed
}
fn capture(
    mut commands: Commands,
    mut capture: ResMut<Capture>,
    viewport: Res<super::viewport::WorldViewport>,
    text: Query<(&Text, &bevy::text::TextLayoutInfo)>,
    assets: Res<AssetServer>,
    skins: Res<crate::bevy_shell::ui::Skins>,
    mut exit: MessageWriter<AppExit>,
) {
    if capture.started.elapsed() > Duration::from_secs(45) {
        capture.result = Some(Err("native layout or capture timed out".into()));
        exit.write(AppExit::error());
        return;
    }
    #[cfg(feature = "system-profile")]
    if std::env::var("OTERYN_FRAME_PROFILE").as_deref() == Ok("1")
        && capture.started.elapsed() < Duration::from_secs(22)
    {
        return;
    }
    if capture.requested
        || viewport.size.x == 0
        // The laid out glyphs below prove the font, also the built-in one that the asset
        // server does not know.
        || !assets.is_loaded_with_dependencies(skins.frame.id())
        || !assets.is_loaded_with_dependencies(skins.inset.id())
        || !text
            .iter()
            .any(|(text, layout)| text.0 == "42/100" && !layout.glyphs.is_empty())
        || capture.expected_panel_text.is_some_and(|expected| {
            !text
                .iter()
                .any(|(text, layout)| text.0 == expected && !layout.glyphs.is_empty())
        })
    {
        return;
    }
    capture.requested = true;
    commands.spawn(Screenshot::primary_window()).observe(
        |event: On<ScreenshotCaptured>,
         mut capture: ResMut<Capture>,
         viewport: Res<super::viewport::WorldViewport>,
         owner: NonSend<HostOwner>,
         mut exit: MessageWriter<AppExit>| {
            let result = event
                .image
                .clone()
                .try_into_dynamic()
                .map_err(|error| error.to_string());
            // CPU layout can precede GPU pipeline compilation. Wait for both real vital
            // bars in readback instead of accepting a cleared first frame as rendering proof.
            if let Ok(image) = &result {
                let rgba = image.to_rgba8();
                let mut health = 0;
                let mut mana = 0;
                for pixel in rgba.pixels() {
                    let [red, green, blue, _] = pixel.0.map(u16::from);
                    health += usize::from(green > red + 50 && green > blue + 50);
                    mana += usize::from(blue > red + 50 && blue > green + 20);
                }
                let map = owner.play.as_ref().is_some_and(|play| {
                    shows_the_map(
                        |at| rgba.get_pixel_checked(at.x, at.y).map(|pixel| pixel.0),
                        *viewport,
                        play.view.scene().view().viewport_px().into(),
                    )
                });
                if health < 100 || mana < 100 || !map {
                    capture.requested = false;
                    return;
                }
            }
            let result = result
                .and_then(|image| image.save(&capture.path).map_err(|error| error.to_string()));
            let succeeded = result.is_ok();
            capture.result = Some(result);
            exit.write(if succeeded {
                AppExit::Success
            } else {
                AppExit::error()
            });
        },
    );
}

#[test]
fn build_app_restores_primary_window_without_native_fixture_assets()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("build-app-layout-{}", std::process::id()));
    let mut layout = crate::window_layout::WindowLayout::default();
    layout.record("window.logical", [40, 80, 1200, 700])?;
    layout.save(&dir.join("client-window-layout.json"))?;
    let options = bevy_shell::Options {
        ui_assets: dir.join("unused-assets"),
        preferences: Some(dir.join("preferences.json")),
        login_settings: None,
        ui_audit: None,
        smoke: false,
        no_gui: false,
    };
    let plugins = DefaultPlugins
        .build()
        .disable::<bevy::winit::WinitPlugin>()
        .disable::<bevy::log::LogPlugin>()
        .set(bevy::render::RenderPlugin {
            render_creation: bevy::render::settings::WgpuSettings {
                backends: None,
                ..default()
            }
            .into(),
            ..default()
        });
    let mut app = bevy_shell::build_app(options, HostOwner::new(None)?, plugins);
    let mut windows = app
        .world_mut()
        .query_filtered::<&Window, With<bevy::window::PrimaryWindow>>();
    let window = windows.single(app.world())?;
    assert_eq!(window.size(), Vec2::new(1200., 700.));
    assert_eq!(
        window.position,
        bevy::window::WindowPosition::At(IVec2::new(40, 80))
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn no_gui_client_updates_without_a_window_or_a_renderer() -> Result<(), Box<dyn std::error::Error>>
{
    let options = bevy_shell::Options {
        ui_assets: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets"),
        preferences: None,
        login_settings: None,
        ui_audit: None,
        smoke: true,
        no_gui: true,
    };
    let plugins = bevy_shell::render_settings::no_gui_plugins().disable::<bevy::log::LogPlugin>();
    let mut app = bevy_shell::build_app(options, HostOwner::new(None)?, plugins);
    bevy_shell::render_settings::install_no_gui(&mut app);
    assert!(app.get_sub_app(bevy::render::RenderApp).is_none());
    // The smoke option ends the real main loop after a few frames.
    assert_eq!(app.run(), AppExit::Success);
    Ok(())
}

/// The check itself must reject what players saw: an interface with a flat grey map area.
#[test]
fn a_grey_area_is_not_accepted_as_a_map() {
    let viewport = super::viewport::WorldViewport {
        origin: UVec2::new(10, 60),
        size: UVec2::new(900, 500),
    };
    let scene = UVec2::new(660, 484);
    assert!(!shows_the_map(|_| Some([70, 70, 70, 255]), viewport, scene));
    let centre = viewport.origin + viewport.size / 2;
    let map = |at: UVec2| {
        Some(if at.as_vec2().distance(centre.as_vec2()) < 8. {
            [220, 40, 40, 255]
        } else {
            [70, 70, 70, 255]
        })
    };
    assert!(shows_the_map(map, viewport, scene));
}
