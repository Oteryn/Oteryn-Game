use super::*;

/// Set `OTERYN_BEVY_SCENE_CAPTURE=1` to qualify these sprites through native GPU
/// readback. The test saves `scene.png` in a fresh temporary directory. Pass
/// `-- --nocapture` to Cargo to see the saved path.
#[test]
fn palette_gauges_health_icons_and_text_reach_bevy_and_native_capture() -> TestResult {
    use crate::play::{PlayView, play_channel};
    use oteryn_session::*;
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    let mut preferences = view.preferences().clone();
    preferences.creature_bars = true;
    preferences.hud_npc_icons = true;
    view.set_preferences(preferences)?;
    let (link, _commands, outbox) = play_channel();
    outbox.bevy_hud_fixture(
        &[],
        Some(ActorVitals {
            health: 50,
            max_health: 100,
            mana: 25,
            max_mana: 100,
            harmony: 3,
            serene: true,
            ..default()
        }),
    );
    let position = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let entity = EntityRef {
        identity: [7; 16],
        generation: 1,
    };
    let actor = WorldSpatialEntity {
        motion: None,
        entity,
        kind: EntityKind::Npc,
        position,
        display_name: None,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 50,
        },
    };
    // NPCs have badges, but only combatants have health bars.
    let creature = WorldSpatialEntity {
        entity: EntityRef {
            identity: [8; 16],
            generation: 1,
        },
        kind: EntityKind::Creature,
        position: ActorPosition { x: 101, ..position },
        ..actor
    };
    view = view.with_entities(vec![actor, creature])?;
    view.set_presentations(
        [actor, creature]
            .map(|entity| VisibleAppearance {
                entity,
                look: None,
                light: None,
                forge_stacks: None,
            })
            .to_vec(),
    )?;
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::ValueText {
                kind: PresentationValueKind::Healed,
                position,
                target: entity,
                attacker: None,
                primary: PresentationValue {
                    value: 8,
                    color: PresentationColor::Orange,
                },
                secondary: None,
                perfect_shot: false,
            },
        }],
    })]);
    assert!(view.tick(&link).is_ok());
    let scene = view.scene();
    let (width, height) = scene.view().viewport_px();
    let [x, y] = scene.view().tile_to_screen(TileCoord::new(100, 100));
    let side = scene.view().tile_px() as f32;
    // Native gauges remain in the packed batch, while Bevy uses its sidebar HUD.
    let native_samples = [
        ([12., 60.], [255, 0, 0]),
        ([100., 60.], [204; 3]),
        ([12., 74.], [0, 0, 255]),
        ([100., 74.], [204; 3]),
        ([12., 89.], [255, 255, 0]),
        ([108., 89.], [204; 3]),
        ([12., 103.], [102, 255, 102]),
    ];
    for (point, rgb) in native_samples {
        let (index, quad) = scene
            .sprites()
            .instances()
            .iter()
            .enumerate()
            .rfind(|(_, quad)| {
                Rect::from_corners(
                    Vec2::from(quad.position),
                    Vec2::from(quad.position) + Vec2::from(quad.size),
                )
                .contains(Vec2::from(point))
            })
            .ok_or("native gauge quad")?;
        assert!(scene.native_hud_quads.contains(&index));
        let atlas = scene.atlas();
        let column = (quad.uv[0] * atlas.width() as f32) as usize;
        let row = (quad.uv[1] * atlas.height() as f32) as usize;
        let offset = (row * atlas.width() as usize + column) * 4;
        assert_eq!(
            &atlas.rgba()[offset..offset + 4],
            &[rgb[0], rgb[1], rgb[2], 255]
        );
    }
    // Actor health, NPC badge and the first lit pixel of the value glyph remain in Bevy.
    let samples = vec![
        // The bar lies over the middle of the tile; the badge hangs right of the place of one.
        ([x + side * 1.5 - 10., y + 2.], [153, 153, 0]),
        ([x + side / 2. + 12., y + 6.], [0, 204, 255]),
        // The glyph starts two pixels left of the OTClient (+24, +8) anchor.
        ([x + 22., y + 9.], [255, 153, 0]),
    ];
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(super::super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(width, height),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    if std::env::var_os("OTERYN_BEVY_SCENE_CAPTURE").is_some() {
        let fixture = crate::play::screenshot::TestDir::new()?;
        let path = fixture.join("scene.png");
        let sprites = app
            .world_mut()
            .query_filtered::<(&Sprite, &Transform, &RenderLayers), With<WorldQuad>>()
            .iter(app.world())
            .map(|(s, t, l)| (s.clone(), *t, l.clone()))
            .collect();
        let handle = app
            .world()
            .resource::<SceneCache>()
            .image
            .as_ref()
            .ok_or("atlas handle")?;
        let atlas = app
            .world()
            .resource::<Assets<Image>>()
            .get(handle)
            .ok_or("atlas image")?
            .clone();
        native_palette_capture(
            UVec2::new(width, height),
            atlas,
            sprites,
            samples.clone(),
            path.clone(),
        )?;
        fixture.keep();
        println!("Scene capture saved to {}", path.display());
    }
    for (point, rgb) in &samples {
        let sprite = app
            .world_mut()
            .query_filtered::<(&Sprite, &Transform), With<WorldQuad>>()
            .iter(app.world())
            .filter(|(s, t)| {
                bounds(
                    s,
                    t,
                    WorldViewport {
                        origin: UVec2::ZERO,
                        size: UVec2::new(width, height),
                    },
                    1.,
                )
                .contains(Vec2::from(*point))
            })
            .max_by(|(_, a), (_, b)| a.translation.z.total_cmp(&b.translation.z))
            .map(|(s, _)| s)
            .ok_or("sample sprite")?;
        assert_eq!(sprite.rect, None, "palette sample at {point:?}");
        assert_eq!(
            sprite.color.to_srgba().to_u8_array(),
            [rgb[0], rgb[1], rgb[2], 255]
        );
    }
    Ok(())
}

fn native_palette_capture(
    size: UVec2,
    atlas: Image,
    sprites: Vec<(Sprite, Transform, RenderLayers)>,
    samples: Vec<([f32; 2], [u8; 3])>,
    path: std::path::PathBuf,
) -> TestResult {
    use bevy::{
        camera::RenderTarget,
        render::view::screenshot::{Screenshot, ScreenshotCaptured},
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(bevy::render::RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: None,
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>(),
    );
    let ready = std::time::Instant::now();
    while app.plugins_state() == bevy::app::PluginsState::Adding {
        if ready.elapsed() > std::time::Duration::from_secs(45) {
            return Err("native renderer initialization timed out".into());
        }
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    let mut image = Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
    image.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.world_mut().spawn((
        Camera2d,
        RenderTarget::Image(target.clone().into()),
        bevy::render::view::Tonemapping::None,
        RenderLayers::layer(1),
    ));
    let atlas = app.world_mut().resource_mut::<Assets<Image>>().add(atlas);
    for (mut sprite, transform, layer) in sprites {
        if sprite.image != Handle::default() {
            sprite.image = atlas.clone();
        }
        app.world_mut().spawn((sprite, transform, layer));
    }
    let result = Arc::new(Mutex::new(None));
    let pending = Arc::new(AtomicBool::new(false));
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(45) {
        if !pending.swap(true, Ordering::Relaxed) {
            let pending = Arc::clone(&pending);
            let output = Arc::clone(&result);
            let samples = samples.clone();
            let path = path.clone();
            app.world_mut()
                .spawn(Screenshot::image(target.clone()))
                .observe(move |event: On<ScreenshotCaptured>| {
                    pending.store(false, Ordering::Relaxed);
                    let Ok(image) = event.image.clone().try_into_dynamic() else {
                        return;
                    };
                    let rgba = image.to_rgba8();
                    if samples.iter().all(|(point, rgb)| {
                        rgba.get_pixel_checked(point[0] as u32, point[1] as u32)
                            .is_some_and(|p| {
                                p.0[..3].iter().zip(rgb).all(|(a, b)| a.abs_diff(*b) <= 1)
                            })
                    }) && let Ok(mut result) = output.lock()
                    {
                        *result = Some(image.save(&path).map_err(|e| e.to_string()));
                    }
                });
        }
        app.update();
        // Headless updates have no window frame pacing. Complete each GPU
        // submission before queuing another frame, including on a mismatch.
        app.world()
            .resource::<bevy::render::renderer::RenderDevice>()
            .poll(bevy::render::render_resource::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .map_err(|error| format!("native GPU readback: {error}"))?;
        if let Some(result) = result.lock().map_err(|_| "capture lock")?.take() {
            drop(app);
            bevy::tasks::tick_global_task_pools_on_main_thread();
            return result.map_err(Into::into);
        }
    }
    drop(app);
    bevy::tasks::tick_global_task_pools_on_main_thread();
    Err("native palette pixel readback timed out".into())
}

type LitVertices = Vec<([f32; 3], [f32; 4])>;

/// Runs one frame of `view` and returns each smooth mesh as (position, colour) vertices:
/// the world, then the minimap.
fn lit_vertices(
    view: crate::play::PlayView,
    size: UVec2,
) -> Result<[LitVertices; 2], Box<dyn std::error::Error>> {
    let (link, _, _) = crate::play::play_channel();
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size,
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    let mut layers = [Vec::new(), Vec::new()];
    let mut meshes = app.world_mut().query::<(&Mesh2d, &RenderLayers)>();
    for (mesh, layer) in meshes.iter(app.world()) {
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(&mesh.0)
            .ok_or("mesh")?;
        use bevy::mesh::VertexAttributeValues::{Float32x3, Float32x4};
        let (Some(Float32x3(positions)), Some(Float32x4(colors))) = (
            mesh.attribute(Mesh::ATTRIBUTE_POSITION),
            mesh.attribute(Mesh::ATTRIBUTE_COLOR),
        ) else {
            return Err("smooth vertices".into());
        };
        layers[usize::from(*layer == RenderLayers::layer(2))]
            .extend(positions.iter().copied().zip(colors.iter().copied()));
    }
    Ok(layers)
}

fn midnight(appearances: Vec<oteryn_session::VisibleAppearance>) -> crate::play::Pushed {
    crate::play::Pushed {
        world_clock: Some(oteryn_session::world_clock::WorldClock {
            tibian_minute: 0,
            light_level: 0,
            light_color: 215,
        }),
        appearances: Some(appearances),
        ..Default::default()
    }
}

#[test]
fn night_does_not_darken_the_minimap() -> TestResult {
    use oteryn_session::{
        ActorPosition,
        world_map::{MapViewHeader, WorldMapViewSnapshot},
    };
    let folder = tempfile::tempdir()?;
    let mut view = crate::play::PlayView::new(TileCoord::new(500, 500), 7, &[])?;
    view.bind_test_minimap(folder.path().into());
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: ActorPosition {
                x: 500,
                y: 500,
                floor: 7,
            },
            first_visible_floor: 7,
        },
        tiles: vec![],
    })?;
    let mut torch = other_player(500)?;
    torch.entity.position.y = 500;
    torch.light = Some((2, 215));
    view.apply_pushed(&midnight(vec![torch]))?;
    assert!(!view.scene().minimap_quad_range().is_empty());
    let [_, minimap] = lit_vertices(view, UVec2::new(640, 480))?;
    assert!(!minimap.is_empty());
    assert!(
        minimap
            .iter()
            .all(|(_, color)| color[..3].iter().all(|channel| *channel == 1.))
    );
    Ok(())
}

/// Early in a step the world is scrolled by almost a tile. The light must be brightest on the
/// player, for its own quads and for the ground under it alike.
#[test]
fn the_own_light_stays_on_the_player_in_the_smooth_mesh() -> TestResult {
    let mut view = crate::play::PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.set_own_identity([3; 16]);
    let mut own = other_player(100)?;
    own.light = Some((3, 215));
    let mut pushed = midnight(vec![own]);
    // Object markers around the player stand for the ground: they are lit and scroll with it.
    pushed.markers = [99_u64, 100, 102]
        .map(|x| oteryn_session::WorldObjectOverlayEntry {
            content_generation: [0; 32],
            placement: (x << 32 | 100 << 16 | 7 << 8).to_be_bytes().to_vec(),
            state: Vec::new(),
            revision: 1,
        })
        .to_vec();
    view.apply_pushed(&pushed)?;
    view.apply(&stepped_to(101, 60_000))?;
    let scene = view.scene();
    let first = scene.tiles().instances().len();
    let own = scene.player_quads().first().ok_or("own quads")?.clone();
    let marker = scene.atlas().uv_rect(crate::map::MARKER_CELL)?;
    let markers: Vec<_> = scene
        .sprites()
        .instances()
        .iter()
        .enumerate()
        .filter(|(index, quad)| quad.uv == marker && !own.contains(index))
        .map(|(index, _)| (first + index) as f32 * 0.001)
        .collect();
    assert_eq!(markers.len(), 3);
    let tile = scene.view().tile_px() as f32;
    let [x, y] = scene.view().tile_to_screen(view.own());
    let (w, h) = scene.view().viewport_px();
    let centre = Vec2::new(x + tile / 2. - w as f32 / 2., h as f32 / 2. - y - tile / 2.);
    let [world, _] = lit_vertices(view, UVec2::new(w, h))?;
    let own: Vec<_> = world
        .iter()
        .filter(|(at, _)| {
            own.clone()
                .any(|index| at[2] == (first + index) as f32 * 0.001)
        })
        .collect();
    let (_, brightest) = own
        .iter()
        .min_by(|a, b| {
            let distance = |at: [f32; 3]| (Vec2::new(at[0], at[1]) - centre).length();
            distance(a.0).total_cmp(&distance(b.0))
        })
        .ok_or("own vertices")?;
    // OTClient applies 0.2 per level in sRGB. A level-three white light
    // peaks at 153/255 before the Bevy vertex colour is linearised.
    let expected = Color::srgb_u8(153, 153, 153).to_linear().red;
    for channel in &brightest[..3] {
        assert!((*channel - expected).abs() < 0.002, "{brightest:?}");
    }
    let ground = world
        .iter()
        .filter(|(at, _)| markers.contains(&at[2]))
        .max_by(|a, b| a.1[0].total_cmp(&b.1[0]))
        .ok_or("ground")?;
    // The light is sampled every 8 pixels, so the brightest sample is the one next to the player.
    assert!(
        (Vec2::new(ground.0[0], ground.0[1]) - centre).length() < 8.,
        "{ground:?} {centre:?}"
    );
    Ok(())
}
