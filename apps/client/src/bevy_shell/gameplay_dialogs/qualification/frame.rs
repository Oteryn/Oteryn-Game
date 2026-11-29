//! Observe the composited Bevy frame from the same app that handles Rotate.
use super::*;
use crate::bevy_shell::game_ui::viewport::{self, WorldCamera, WorldViewport};
use bevy::{
    camera::{ClearColorConfig, RenderTarget, visibility::RenderLayers},
    render::{RenderPlugin, view::Tonemapping},
    window::{RawHandleWrapper, WindowWrapper},
};
use winit::{event_loop::EventLoop, platform::x11::EventLoopBuilderExtX11};

#[derive(Resource)]
struct NativeWindow(WindowWrapper<winit::window::Window>);

thread_local! {
    static EVENT_LOOP: std::cell::OnceCell<EventLoop<()>> = const { std::cell::OnceCell::new() };
}

fn open_window(size: UVec2) -> Result<NativeWindow> {
    EVENT_LOOP.with(|slot| {
        if slot.get().is_none() {
            let event_loop = EventLoop::builder()
                .with_x11()
                .with_any_thread(true)
                .build()?;
            slot.set(event_loop)
                .map_err(|_| "I09 event loop already initialized")?;
        }
        #[expect(deprecated, reason = "the qualification driver manually advances Bevy")]
        let window = slot.get().ok_or("I09 event loop missing")?.create_window(
            winit::window::Window::default_attributes()
                .with_title("Oteryn I09 qualification")
                .with_decorations(false)
                .with_position(winit::dpi::PhysicalPosition::new(0, 0))
                .with_inner_size(winit::dpi::PhysicalSize::new(size.x, size.y)),
        )?;
        Ok(NativeWindow(WindowWrapper::new(window)))
    })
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
    let native = open_window(UVec2::new(
        window.physical_width(),
        window.physical_height(),
    ))?;
    world
        .entity_mut(window_entity)
        .insert(RawHandleWrapper::new(&native.0)?);
    world.insert_resource(native);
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
    app.init_resource::<WorldViewport>()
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

// Read the visible X11 desktop. An unmapped window or an unpresented swapchain
// cannot supply matching pixels through the desktop, even if Bevy rendered them.
fn desktop_pixels(window: &NativeWindow) -> Result<(UVec2, Vec<u8>)> {
    let position = window.0.inner_position()?;
    let size = window.0.inner_size();
    let geometry = format!(
        "{}x{}{:+}{:+}",
        size.width, size.height, position.x, position.y
    );
    let output = std::process::Command::new("timeout")
        .args([
            "1s", "import", "-window", "root", "-crop", &geometry, "-depth", "8", "rgba:-",
        ])
        .output()?;
    let size = UVec2::new(size.width, size.height);
    if !output.status.success() || output.stdout.len() != size.x as usize * size.y as usize * 4 {
        return Err(format!(
            "I09 native desktop read failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok((size, output.stdout))
}

fn read_pixel(size: UVec2, rgba: &[u8], point: UVec2) -> Option<[u8; 4]> {
    if point.x >= size.x || point.y >= size.y {
        return None;
    }
    let offset = (point.y as usize * size.x as usize + point.x as usize) * 4;
    rgba.get(offset..offset + 4)?.try_into().ok()
}

pub(super) fn observe(
    app: &mut App,
    index: usize,
    expected: &ChairTexture,
    alternate: &ChairTexture,
) -> Result<Option<Instant>> {
    let world = app.world_mut();
    if !active_world_camera(world) {
        return Ok(None);
    }
    let samples = chair_samples(world, index, expected, alternate)?;
    let (size, rgba) = desktop_pixels(world.resource::<NativeWindow>())?;
    Ok(matches_samples(&samples, |point| read_pixel(size, &rgba, point)).then(Instant::now))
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
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            app.update();
            if !active_world_camera(app.world_mut()) {
                continue;
            }
            let viewport = *app.world().resource::<WorldViewport>();
            let center = viewport.origin + viewport.size / 2;
            let window = app.world().resource::<NativeWindow>();
            let (size, rgba) = desktop_pixels(window)?;
            if matches_pixel([144, 30, 55], read_pixel(size, &rgba, center)) {
                crate::bevy_shell::input::hits::qualification_right_click(
                    &mut app,
                    TileCoord::new(100, 100),
                )?;
                let window = app.world().resource::<NativeWindow>();
                window.0.set_visible(false);
                let (size, rgba) = desktop_pixels(window)?;
                assert!(
                    !matches_pixel([144, 30, 55], read_pixel(size, &rgba, center)),
                    "I09 accepted pixels from an unmapped window"
                );
                return Ok(());
            }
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
