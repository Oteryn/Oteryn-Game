use super::*;
#[test]
fn t060_selected_engine_and_aa_survive_restart_and_live_input_queue()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{SettingsState, play_channel};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    use oteryn_renderer::{Antialiasing, GraphicsEngine};
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("t060-select.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    let mut preferences = settings.preferences.clone();
    preferences.graphics.engine = GraphicsEngine::Vulkan;
    preferences.graphics.antialiasing = Antialiasing::Msaa4;
    settings.apply(preferences);
    let mut settings = SettingsState::new(Some(path.clone()));
    let mut play = view()?;
    settings.restore(&mut play, [960, 540])?;
    assert_eq!(play.preferences().graphics.engine, GraphicsEngine::Vulkan);
    assert_eq!(play.preferences().graphics.antialiasing.samples(), 4);
    let (link, mut commands, _) = play_channel();
    let (events, opened) = settings.input(&[NormalizedInputEvent::Key {
        code: KeyCode::ARROW_UP,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }]);
    assert!(!opened);
    play.arrow(crate::input::arrow_step(&events, false).ok_or("missing movement")?);
    play.tick(&link).map_err(|_| "tick failed")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(crate::input::StepDir::North)
    );
    assert!(commands.try_recv().is_err());
    let legacy: crate::play::GraphicsPreferences = serde_json::from_str("{}")?;
    assert_eq!(legacy.engine, GraphicsEngine::Direct3D12);
    assert_eq!(legacy.antialiasing, Antialiasing::Off);
    assert!(
        serde_json::from_str::<crate::play::GraphicsPreferences>(r#"{"antialiasing":"Unknown"}"#)
            .is_err()
    );
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn t060_graphics_settings_restore_into_real_scene_and_presentation_request()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::SettingsState;
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("t060-graphics.json");
    let mut state = SettingsState::new(Some(path.clone()));
    let mut prefs = state.preferences.clone();
    prefs.ui_scale = 100;
    prefs.graphics.fullscreen = true;
    prefs.graphics.vsync = false;
    prefs.graphics.integer_scaling = true;
    state.apply(prefs);
    let mut state = SettingsState::new(Some(path.clone()));
    let mut play = view()?;
    state.restore(&mut play, [3200, 1100])?;
    assert_eq!(play.scene().view().tile_px(), 96);
    assert!(play.preferences().graphics.fullscreen);
    assert_eq!(
        play.preferences().graphics.presentation(),
        oteryn_renderer::PresentationMode::Unlocked
    );
    let mut changed = play.preferences().clone();
    changed.graphics.integer_scaling = false;
    play.set_preferences(changed)?;
    assert_eq!(play.scene().view().tile_px(), 100);
    play.set_world_viewport([1350, 1100])?;
    assert_eq!(play.scene().view().tile_px(), 90);
    let mut windowed = play.preferences().clone();
    windowed.graphics.fullscreen = false;
    play.set_preferences(windowed.clone())?;
    // The map fills the window; at its own scale it keeps the native size.
    assert_eq!(play.scene().view().tile_px(), 90);
    windowed.graphics.fit_viewport = false;
    play.set_preferences(windowed)?;
    assert_eq!(play.scene().view().tile_px(), 48);
    assert_eq!(oteryn_renderer::GRAPHICS_ENGINE.label(), "Direct3D 12");
    assert_eq!(oteryn_renderer::ANTIALIASING.samples(), 1);
    let mut integral = play.preferences().clone();
    integral.graphics.integer_scaling = true;
    for zoom in [80, 100, 125, 150, 180] {
        integral.ui_scale = zoom;
        play.set_preferences(integral.clone())?;
        assert_eq!(
            play.scene().view().tile_px() % oteryn_renderer::PAGE_CELL_PX,
            0
        );
    }
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn graphics_preferences_reach_live_scene_lighting_and_gpu_floor_separation()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{Pushed, SettingsState};
    use oteryn_session::{world_clock::WorldClock, world_weather::WorldWeather};
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("t062.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    let mut play = view()?;
    let mut map = crate::play::tests::feature_local_world_view::live_snapshot(100);
    let mut below = map.tiles[0].clone();
    below.position = ActorPosition {
        x: 99,
        y: 199,
        floor: 1,
    };
    map.tiles.push(below);
    play.set_live_map(&map)?;
    play.apply_pushed(&Pushed {
        world_clock: Some(WorldClock {
            tibian_minute: 0,
            light_level: 0,
            light_color: 215,
        }),
        ..Default::default()
    })?;
    let mut preferences = settings.preferences.clone();
    preferences.graphics.ambient = 80;
    preferences.graphics.separator = 50;
    preferences.graphics.indoor = 25;
    preferences.graphics.cloud = 50;
    preferences.visible_panels.retain(|id| id != "minimap");
    settings.apply(preferences);
    let mut restored = SettingsState::new(Some(path.clone()));
    restored.restore(&mut play, [960, 540])?;
    assert_eq!(play.scene().sprites().lighting.ambient, [204; 3]);
    let gpu_rgb = |play: &crate::play::PlayView| {
        let batch = play.scene().sprites();
        batch
            .lighting
            .instance_bytes(batch.instances())
            .as_chunks::<{ oteryn_renderer::lighting::LIT_INSTANCE_BYTES }>()
            .0
            .iter()
            .map(|row| f32::from_ne_bytes([row[32], row[33], row[34], row[35]]))
            .collect::<Vec<_>>()
    };
    let rgb = gpu_rgb(&play);
    assert!(
        rgb[0] < rgb[1],
        "the lower floor must be darker in the GPU upload"
    );
    play.apply_pushed(&Pushed {
        world_weather: Some(WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind: 3,
            intensity: 3,
        }),
        ..Default::default()
    })?;
    assert_eq!(play.scene().sprites().lighting.ambient, [102; 3]);
    play.apply_pushed(&Pushed {
        own: Some(ActorPosition {
            x: 100,
            y: 200,
            floor: 8,
        }),
        ..Default::default()
    })?;
    assert_eq!(play.scene().sprites().lighting.ambient, [153; 3]);
    let mut invalid = play.preferences().clone();
    invalid.graphics.separator = 101;
    assert!(play.set_preferences(invalid).is_err());
    let mut disabled = play.preferences().clone();
    disabled.show_lights = false;
    play.set_preferences(disabled)?;
    assert_eq!(play.scene().sprites().lighting.ambient, [255; 3]);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn fit_game_window_mode_recalculates_tiles_after_resize() -> Result<(), Box<dyn std::error::Error>>
{
    let mut play = view()?;
    let mut prefs = play.preferences().clone();
    let mut saved = serde_json::to_value(prefs.graphics)?;
    saved["fit_viewport"] = true.into();
    prefs.graphics = serde_json::from_value(saved)?;
    play.set_preferences(prefs)?;
    for side in [64, 80] {
        play.set_world_viewport([
            side * crate::scene::SCENE_COLUMNS,
            side * crate::scene::SCENE_ROWS,
        ])?;
        assert_eq!(play.scene().view().tile_px(), side);
    }
    Ok(())
}

#[test]
fn renderer_startup_reads_engine_applied_by_a_character() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::play::SettingsState;
    use oteryn_renderer::GraphicsEngine;
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.select_character(Some([9; 16]));
    let mut preferences = settings.preferences.clone();
    preferences.graphics.engine = GraphicsEngine::Vulkan;
    settings.apply(preferences);
    let mut startup = SettingsState::new(Some(path));
    assert_eq!(startup.preferences.graphics.engine, GraphicsEngine::Vulkan);
    startup.select_character(Some([8; 16]));
    assert_eq!(startup.preferences.graphics.engine, GraphicsEngine::Vulkan);
    Ok(())
}

/// A resize rebuilds only the backdrop, so it must address the drawn atlas at once.
#[test]
fn a_resized_backdrop_addresses_the_grown_atlas() -> Result<(), Box<dyn std::error::Error>> {
    let mut play = view()?;
    let mut prefs = play.preferences().clone();
    let mut saved = serde_json::to_value(prefs.graphics)?;
    saved["fit_viewport"] = true.into();
    prefs.graphics = serde_json::from_value(saved)?;
    play.set_preferences(prefs)?;
    let width = play.scene().atlas().width();
    play.set_presentations(vec![oteryn_session::VisibleAppearance {
        entity: oteryn_session::WorldSpatialEntity {
            motion: None,
            display_name: Some(
                oteryn_session::EntityDisplayName::new("Orc Warlord")
                    .map_err(|error| format!("{error:?}"))?,
            ),
            kind: oteryn_session::EntityKind::Creature,
            entity: oteryn_session::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position: oteryn_session::ActorPosition {
                x: 101,
                y: 200,
                floor: 0,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        look: None,
        light: None,
        forge_stacks: None,
    }])?;
    assert!(play.scene().atlas().width() > width);
    play.set_world_viewport([
        80 * crate::scene::SCENE_COLUMNS,
        80 * crate::scene::SCENE_ROWS,
    ])?;
    let black = play
        .scene()
        .atlas()
        .uv_rect(oteryn_renderer::world::BLACK_CELL)?;
    assert!(
        play.scene()
            .tiles()
            .instances()
            .iter()
            .all(|tile| tile.uv == black)
    );
    Ok(())
}

#[test]
fn fullscreen_map_zoom_keeps_square_tiles_inside_the_hud() {
    let mut graphics = crate::play::GraphicsPreferences {
        fullscreen: true,
        fit_viewport: false,
        ..Default::default()
    };
    assert_eq!(graphics.tile_pixels(100, [3200, 1100]), 100);
    // 17 by 13 tiles fill the same place.
    assert_eq!(graphics.tile_pixels(80, [3200, 1100]), 84);
    graphics.fit_viewport = true;
    assert_eq!(graphics.tile_pixels(80, [3200, 1100]), 84);
    graphics.integer_scaling = true;
    assert_eq!(graphics.tile_pixels(100, [3200, 330]), 30);
}

#[test]
fn fitted_map_uses_the_largest_square_tiles_after_resize() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::scene::{SCENE_COLUMNS, SCENE_ROWS};
    let mut play = view()?;
    for [width, height] in [
        [1280, 720],
        [1920, 1080],
        [2560, 1440],
        [3440, 1440],
        [3840, 2160],
        [900, 1080],
    ] {
        play.set_world_viewport([width, height])?;
        let tile = play.scene().view().tile_px();
        assert!(tile * SCENE_COLUMNS <= width && tile * SCENE_ROWS <= height);
        assert!((tile + 1) * SCENE_COLUMNS > width || (tile + 1) * SCENE_ROWS > height);
    }
    Ok(())
}

#[test]
fn a_closer_map_keeps_its_place_and_a_farther_one_shows_fog_around_the_live_tiles()
-> Result<(), Box<dyn std::error::Error>> {
    let mut play = view()?;
    let mut preferences = play.preferences().clone();
    preferences.graphics.fit_viewport = true;
    preferences.graphics.integer_scaling = false;
    preferences.graphics.even_scaling = false;
    play.set_world_viewport([960, 704])?;
    for (percent, columns, rows, tile) in [
        (100, 15, 11, 64),
        (122, 13, 9, 73),
        (157, 9, 7, 100),
        (85, 17, 13, 54),
        (41, 37, 27, 25),
    ] {
        preferences.ui_scale = percent;
        play.set_preferences(preferences.clone())?;
        let scene = play.scene();
        assert_eq!((scene.size().columns, scene.size().rows), (columns, rows));
        assert_eq!(scene.view().tile_px(), tile);
        assert_eq!(scene.shown_px(), (columns * tile, rows * tile));
        // The world itself is drawn no farther than the server keeps it current.
        let live = (columns.min(15) * tile, rows.min(11) * tile);
        assert_eq!(scene.view().viewport_px(), live);
        assert_eq!(scene.fogged(), percent < 100);
    }
    Ok(())
}
