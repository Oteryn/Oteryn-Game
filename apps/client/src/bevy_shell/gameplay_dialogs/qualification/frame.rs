//! Observe the composited Bevy frame from the same app that handles Rotate.
use super::*;
use crate::bevy_shell::game_ui::viewport::{self, WorldCamera, WorldViewport};
use bevy::{
    camera::{ClearColorConfig, NormalizedRenderTarget, RenderTarget, visibility::RenderLayers},
    render::{
        Render, RenderApp, RenderPlugin, RenderSystems,
        camera::ExtractedCamera,
        render_resource::{TextureFormat, TextureUsages},
        view::{
            Tonemapping,
            screenshot::{Screenshot, ScreenshotCaptured},
        },
    },
};
use std::sync::{Arc, Mutex};

#[derive(Resource)]
struct TargetImage(Handle<Image>);

#[derive(Resource)]
struct CameraOutput {
    window: NormalizedRenderTarget,
    image: NormalizedRenderTarget,
}

pub(super) fn add_plugins(app: &mut App) {
    app.add_plugins((
        RenderPlugin {
            synchronous_pipeline_compilation: true,
            ..default()
        },
        bevy::core_pipeline::CorePipelinePlugin,
        bevy::sprite::SpritePlugin,
        bevy::sprite_render::SpriteRenderPlugin,
        bevy::ui_render::UiRenderPlugin,
    ));
}

pub(super) fn install(app: &mut App) -> Result {
    let started = Instant::now();
    while app.plugins_state() == bevy::app::PluginsState::Adding {
        if started.elapsed() >= Duration::from_secs(45) {
            return Err("I09 renderer initialization timed out".into());
        }
        bevy::tasks::tick_global_task_pools_on_main_thread();
        std::thread::yield_now();
    }
    app.finish();
    app.cleanup();
    let world = app.world_mut();
    let mut windows =
        world.query_filtered::<(Entity, &Window), With<bevy::window::PrimaryWindow>>();
    let (window_entity, window) = windows.single(world)?;
    let window_target = RenderTarget::default()
        .normalize(Some(window_entity))
        .ok_or("I09 primary window target missing")?;
    let mut image = Image::new_target_texture(
        window.physical_width(),
        window.physical_height(),
        TextureFormat::Rgba8UnormSrgb,
        None,
    );
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let mut ui = world.query_filtered::<Entity, With<bevy::ui::IsDefaultUiCamera>>();
    let ui = ui.single(world)?;
    world.entity_mut(ui).insert((
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        Tonemapping::None,
    ));
    let image_target = RenderTarget::Image(target.clone().into())
        .normalize(None)
        .ok_or("I09 framebuffer target missing")?;
    app.get_sub_app_mut(RenderApp)
        .ok_or("I09 render sub-app missing")?
        .insert_resource(CameraOutput {
            window: window_target,
            image: image_target,
        })
        .add_systems(
            Render,
            redirect_extracted_cameras
                .after(RenderSystems::ExtractCommands)
                .before(RenderSystems::CreateViews),
        );
    app.insert_resource(TargetImage(target))
        .init_resource::<WorldViewport>()
        .add_systems(Startup, (viewport::setup, set_world_tonemapping).chain())
        .add_systems(
            PostUpdate,
            viewport::project.after(bevy::ui::UiSystems::PostLayout),
        );
    *app.world_mut().resource_mut::<WorldViewport>() = WorldViewport::default();
    Ok(())
}

fn set_world_tonemapping(mut commands: Commands, cameras: Query<Entity, With<WorldCamera>>) {
    for camera in &cameras {
        commands.entity(camera).insert(Tonemapping::None);
    }
}

// Keep the real window target for Bevy UI picking and Winit mouse ownership.
// Only the renderer sends the composed frame to the offscreen readback image.
fn redirect_extracted_cameras(output: Res<CameraOutput>, mut cameras: Query<&mut ExtractedCamera>) {
    for mut camera in &mut cameras {
        if camera.target.as_ref() == Some(&output.window) {
            camera.target = Some(output.image.clone());
        }
    }
}

fn active_world_camera(world: &mut World) -> bool {
    let viewport = *world.resource::<WorldViewport>();
    let mut windows = world.query_filtered::<Entity, With<bevy::window::PrimaryWindow>>();
    let primary_window = windows.single(world).ok();
    let target = RenderTarget::default().normalize(primary_window);
    let mut cameras =
        world.query_filtered::<(&Camera, &RenderTarget, &RenderLayers), With<WorldCamera>>();
    cameras
        .single(world)
        .is_ok_and(|(camera, render_target, layers)| {
            camera.is_active
                && target.is_some()
                && render_target.normalize(primary_window) == target
                && layers.intersects(&RenderLayers::layer(1))
                && camera.viewport.as_ref().is_some_and(|v| {
                    v.physical_position == viewport.origin
                        && v.physical_size == viewport.size
                        && v.physical_size.min_element() > 0
                })
        })
}

type Pixel = (UVec2, [u8; 3]);

#[derive(Default)]
pub(super) struct Capture {
    pending: Option<Arc<Mutex<Option<Option<Instant>>>>>,
}

impl Capture {
    pub(super) fn observe(
        &mut self,
        app: &mut App,
        index: usize,
        expected: &ChairTexture,
        alternate: &ChairTexture,
    ) -> Result<Option<Instant>> {
        let world = app.world_mut();
        if !active_world_camera(world) {
            self.pending = None;
            return Ok(None);
        }
        if let Some(pending) = &self.pending {
            let result = pending.lock().map_err(|_| "I09 screenshot mutex")?.take();
            if let Some(at) = result {
                self.pending = None;
                return Ok(at);
            }
            return Ok(None);
        }
        let samples = chair_samples(world, index, expected, alternate)?;
        let target = world.resource::<TargetImage>().0.clone();
        let result = Arc::new(Mutex::new(None));
        let output = Arc::clone(&result);
        world
            .spawn(Screenshot::image(target))
            .observe(move |event: On<ScreenshotCaptured>| {
                let at = Instant::now();
                let matches = event.image.clone().try_into_dynamic().is_ok_and(|image| {
                    let rgba = image.to_rgba8();
                    let read = |point: UVec2| rgba.get_pixel_checked(point.x, point.y).map(|p| p.0);
                    let matches = matches_samples(&samples, read);
                    if !matches && let Some(&(point, expected)) = samples.iter()
                        .find(|&&(point, expected)| !matches_pixel(expected, read(point)))
                    {
                        eprintln!("I09 frame sample mismatch at {point:?}: expected {expected:?}, got {:?}", read(point));
                    }
                    matches
                });
                if let Ok(mut result) = output.lock() {
                    // A mismatch resets this capture so the next frame is observed.
                    *result = Some(matches.then_some(at));
                }
            });
        self.pending = Some(result);
        Ok(None)
    }
}

fn matches_samples(samples: &[Pixel], read: impl Fn(UVec2) -> Option<[u8; 4]>) -> bool {
    samples.len() >= 8
        && samples
            .iter()
            .all(|&(point, expected)| matches_pixel(expected, read(point)))
}

fn matches_pixel(expected: [u8; 3], actual: Option<[u8; 4]>) -> bool {
    actual.is_some_and(|actual| {
        actual[3] == 255
            && actual[..3]
                .iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 7)
    })
}

fn pixel_centers(start: f32, end: f32) -> std::ops::Range<i32> {
    (start - 0.5).ceil() as i32..(end - 0.5).ceil() as i32
}

// At a nearest-neighbor texel boundary, rasterizer interpolation can round
// to either side. Only sample texels whose source lookup is unambiguous.
fn unambiguous_texel(texel: Vec2) -> bool {
    (texel - texel.round()).abs().min_element() >= 0.01
}

fn overlay_covers(
    atlas: &oteryn_renderer::AtlasImage,
    quad: &oteryn_renderer::QuadInstance,
    point: Vec2,
) -> bool {
    let fraction = (point - Vec2::from(quad.position)) / Vec2::from(quad.size);
    if !fraction.cmpge(Vec2::ZERO).all() || !fraction.cmplt(Vec2::ONE).all() {
        return false;
    }
    let uv = Vec2::new(quad.uv[0], quad.uv[1])
        + fraction * Vec2::new(quad.uv[2] - quad.uv[0], quad.uv[3] - quad.uv[1]);
    let texel = uv * Vec2::new(atlas.width() as f32, atlas.height() as f32);
    // Reject a witness if either nearest-texel choice can cover it.
    [-0.01, 0.01].into_iter().any(|dy| {
        [-0.01, 0.01].into_iter().any(|dx| {
            let sample = (texel + Vec2::new(dx, dy)).floor().as_uvec2();
            let at = (sample.y as usize * atlas.width() as usize + sample.x as usize) * 4;
            sample.x < atlas.width() && sample.y < atlas.height() && atlas.rgba()[at + 3] != 0
        })
    })
}

fn chair_samples(
    world: &World,
    index: usize,
    chair: &ChairTexture,
    alternate: &ChairTexture,
) -> Result<Vec<Pixel>> {
    use oteryn_renderer::lighting::QuadLayer;
    let owner = world.non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("I09 screenshot play missing")?;
    let scene = play.view.scene();
    let quad = scene
        .sprites()
        .instances()
        .get(index)
        .ok_or("I09 screenshot chair quad missing")?;
    let atlas = scene.atlas();
    let cell = atlas.cell_px() as usize;
    let viewport = *world.resource::<WorldViewport>();
    let (w, h) = scene.view().viewport_px();
    let origin = viewport.origin.as_vec2() + viewport.scene_offset(UVec2::new(w, h));
    let scroll = play
        .view
        .camera_offset(std::time::Instant::now())
        .map_or(Vec2::ZERO, Vec2::from);
    let local = Vec2::from(quad.position);
    let size = Vec2::from(quad.size);
    let lighting = &scene.sprites().lighting;
    let scene_sprites = scene.sprites().instances();
    let minimap = scene.minimap_quad_range();
    let player_quads = scene.player_quads();
    let shared_frontend = play.link.uses_shared_frontend();
    let overlays = scene_sprites
        .iter()
        .enumerate()
        .skip(index + 1)
        .filter(|(i, _)| {
            !minimap.contains(i) && (!shared_frontend || !scene.native_hud_quads.contains(i))
        })
        .map(|(i, quad)| {
            let follows_player = player_quads.iter().any(|range| range.contains(&i));
            (quad, if follows_player { Vec2::ZERO } else { scroll })
        })
        .filter(|(quad, overlay_scroll)| {
            let start = Vec2::from(quad.position) + *overlay_scroll;
            start.cmplt(local + scroll + size).all()
                && (start + Vec2::from(quad.size)).cmpgt(local + scroll).all()
        })
        .collect::<Vec<_>>();
    let mut samples = Vec::new();
    let screen = origin + local + scroll;
    let clip_min = viewport.origin.as_vec2().max(origin);
    let clip_max = (viewport.origin + viewport.size)
        .as_vec2()
        .min(origin + Vec2::new(w as f32, h as f32));
    let min = screen.max(clip_min);
    let max = (screen + size).min(clip_max);
    for py in pixel_centers(min.y, max.y) {
        for px in pixel_centers(min.x, max.x) {
            let point = Vec2::new(px as f32, py as f32);
            let fraction = (point + Vec2::splat(0.5) - screen) / size;
            let source = (fraction * cell as f32).as_uvec2();
            let x = source.x as usize;
            let y = source.y as usize;
            let offset = (y * cell + x) * 4;
            let Some(&[r, g, b, 255]) = chair
                .pixels
                .get(offset..offset + 4)
                .and_then(|p| <&[u8; 4]>::try_from(p).ok())
            else {
                continue;
            };
            let other_x = x as i32 + chair.offset[0] - alternate.offset[0];
            let other_y = y as i32 + chair.offset[1] - alternate.offset[1];
            let other = (0..cell as i32).contains(&other_x)
                && (0..cell as i32).contains(&other_y)
                && alternate.pixels[((other_y as usize * cell + other_x as usize) * 4)..][..4]
                    == [r, g, b, 255];
            if other {
                continue;
            }
            let uv = Vec2::new(quad.uv[0], quad.uv[1])
                + fraction * Vec2::new(quad.uv[2] - quad.uv[0], quad.uv[3] - quad.uv[1]);
            let texel = uv * Vec2::new(atlas.width() as f32, atlas.height() as f32);
            let scene_point = point + Vec2::splat(0.5) - origin;
            if !unambiguous_texel(texel)
                || overlays
                    .iter()
                    .any(|(overlay, scroll)| overlay_covers(atlas, overlay, scene_point - scroll))
            {
                continue;
            }
            let atlas_x = texel.x.floor() as usize;
            let atlas_y = texel.y.floor() as usize;
            let at = (atlas_y * atlas.width() as usize + atlas_x) * 4;
            let tint = if lighting.sources.is_empty() {
                lighting.quad_tint(quad, index, QuadLayer::Overlay)
            } else {
                lighting.quad_tint_at(
                    quad,
                    index,
                    QuadLayer::Overlay,
                    (local + size * fraction).into(),
                )
            };
            let mut expected = [0_u8; 3];
            for channel in 0..3 {
                let color = Srgba::gray(f32::from(atlas.rgba()[at + channel]) / 255.);
                let linear = LinearRgba::from(color).red * tint[channel];
                expected[channel] = Srgba::from(LinearRgba::gray(linear)).to_u8_array()[0];
            }
            if expected.iter().copied().max().unwrap_or_default() >= 24 {
                samples.push((point.as_uvec2(), expected));
            }
        }
    }
    if samples.len() < 8 {
        return Err(
            "I09 no distinguishing opaque chair samples inside the shipped camera viewport".into(),
        );
    }
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i09_signature_excludes_ambiguous_texels_and_painted_over_pixels() -> Result {
        use oteryn_renderer::{AtlasImage, QuadInstance};

        assert!(!unambiguous_texel(Vec2::new(2.5, 3.0)));
        assert!(unambiguous_texel(Vec2::new(2.5, 3.25)));
        let atlas = AtlasImage::new(1, 2, 1, vec![0, 0, 0, 0, 0, 0, 0, 255])?;
        let overlay = QuadInstance {
            position: [8., 8.],
            size: [4., 4.],
            uv: [0., 0., 1., 1.],
        };
        assert!(!overlay_covers(&atlas, &overlay, Vec2::new(8.5, 9.5)));
        assert!(overlay_covers(&atlas, &overlay, Vec2::new(10., 9.5)));
        assert!(overlay_covers(&atlas, &overlay, Vec2::new(11.5, 9.5)));
        assert!(!overlay_covers(&atlas, &overlay, Vec2::new(12.5, 9.5)));
        Ok(())
    }

    #[test]
    fn i09_signature_uses_covered_gpu_pixel_centers_at_fractional_edges() {
        assert_eq!(pixel_centers(1.6, 3.6).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(pixel_centers(1.2, 3.2).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(pixel_centers(1.5, 3.5).collect::<Vec<_>>(), [1, 2]);
        assert!(pixel_centers(4.0, 3.0).is_empty());
    }

    #[test]
    fn i09_renderer_registers_before_fixture_entities_and_composites_pixels() -> Result {
        if std::env::var_os("OTERYN_I09_GPU_TEST").is_none() {
            return Ok(());
        }
        let view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
        let (mut app, _, _) =
            crate::bevy_shell::input::hits::qualification_input(view, Some(add_plugins))?;
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets");
        crate::bevy_shell::ui::install_font_fallback(&mut app, &assets);
        let skins = crate::bevy_shell::ui::load_skins(
            app.world().resource::<AssetServer>(),
            app.world()
                .contains_resource::<crate::bevy_shell::BuiltInFont>(),
        );
        app.insert_resource(skins);
        install(&mut app)?;
        app.world_mut().spawn((
            Sprite::from_color(Color::srgb_u8(144, 30, 55), Vec2::splat(40.)),
            Transform::from_xyz(0., 0., 1.),
            RenderLayers::layer(1),
        ));
        let target = app.world().resource::<TargetImage>().0.clone();
        let done = Arc::new(Mutex::new(false));
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            app.update();
            if *done.lock().map_err(|_| "fixture screenshot mutex")? {
                crate::bevy_shell::input::hits::qualification_right_click(
                    &mut app,
                    TileCoord::new(100, 100),
                )?;
                return Ok(());
            }
            if !active_world_camera(app.world_mut()) {
                continue;
            }
            let viewport = *app.world().resource::<WorldViewport>();
            let center = viewport.origin + viewport.size / 2;
            let output = Arc::clone(&done);
            app.world_mut()
                .spawn(Screenshot::image(target.clone()))
                .observe(move |event: On<ScreenshotCaptured>| {
                    if let Ok(image) = event.image.clone().try_into_dynamic()
                        && matches_pixel(
                            [144, 30, 55],
                            image
                                .to_rgba8()
                                .get_pixel_checked(center.x, center.y)
                                .map(|p| p.0),
                        )
                        && let Ok(mut output) = output.lock()
                    {
                        *output = true;
                    }
                });
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("I09 fixture compositor never presented the expected pixel".into())
    }

    #[test]
    fn i09_inactive_shipped_camera_cannot_supply_frame_evidence() {
        let mut world = World::new();
        let size = UVec2::new(640, 480);
        world.insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size,
        });
        world.spawn((Window::default(), bevy::window::PrimaryWindow));
        let camera = world
            .spawn((
                WorldCamera,
                Camera {
                    viewport: Some(bevy::camera::Viewport {
                        physical_size: size,
                        ..default()
                    }),
                    ..default()
                },
                RenderTarget::default(),
                RenderLayers::layer(1),
            ))
            .id();
        assert!(active_world_camera(&mut world));
        if let Some(mut camera) = world.get_mut::<Camera>(camera) {
            camera.is_active = false;
        }
        assert!(!active_world_camera(&mut world));
    }

    #[test]
    fn i09_missing_or_old_chair_pixels_cannot_supply_frame_evidence() {
        let samples = (1..=8)
            .map(|x| (UVec2::new(x, 2), [120, 75, 40]))
            .collect::<Vec<_>>();
        assert!(matches_samples(&samples, |_| Some([120, 75, 40, 255])));
        assert!(!matches_samples(&samples, |_| None));
        assert!(!matches_samples(&samples, |_| Some([0, 0, 0, 255])));
        assert!(!matches_samples(&samples, |point| {
            Some(if point.x == 4 {
                [45, 50, 63, 255]
            } else {
                [120, 75, 40, 255]
            })
        }));
    }
}
