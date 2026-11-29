//! Observe the composited Bevy frame from the same app that handles Rotate.
use super::*;
use crate::bevy_shell::game_ui::viewport::{self, WorldCamera, WorldViewport};
use bevy::{
    camera::{ClearColorConfig, RenderTarget, visibility::RenderLayers},
    render::{RenderPlugin, view::Tonemapping},
};

pub(super) fn add_plugins(app: &mut App) {
    app.add_plugins((
        bevy::a11y::AccessibilityPlugin,
        bevy::winit::WinitPlugin {
            run_on_any_thread: true,
        },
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
    let world = app.world_mut();
    let mut windows = world.query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>();
    let mut window = windows.single_mut(world)?;
    window.position = bevy::window::WindowPosition::At(IVec2::ZERO);
    window.decorations = false;
    window.resizable = false;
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
    app.insert_resource(bevy::winit::WinitSettings::continuous())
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
fn desktop_pixels(window: &winit::window::Window) -> Result<(UVec2, Vec<u8>)> {
    let position = window.inner_position()?;
    let size = window.inner_size();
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

fn with_window<T>(
    world: &mut World,
    action: impl FnOnce(&winit::window::Window) -> Result<T>,
) -> Result<Option<T>> {
    let entity = world
        .query_filtered::<Entity, With<bevy::window::PrimaryWindow>>()
        .single(world)?;
    bevy::winit::WINIT_WINDOWS.with(|windows| {
        let windows = windows.borrow();
        windows
            .get_window(entity)
            .map(|window| action(window))
            .transpose()
    })
}

pub(super) fn move_pointer(world: &mut World, point: Vec2) -> Result {
    with_window(world, |window| {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let id = match window.window_handle()?.as_raw() {
            RawWindowHandle::Xlib(window) => window.window.to_string(),
            RawWindowHandle::Xcb(window) => window.window.get().to_string(),
            _ => return Err("I09 native pointer requires an X11 window".into()),
        };
        let origin = window.inner_position()?;
        let x = (origin.x + point.x.round() as i32).to_string();
        let y = (origin.y + point.y.round() as i32).to_string();
        // Cross a neighbouring pixel first so that a new window receives motion
        // even if the pointer was already at the target on the desktop.
        let previous_x = (origin.x + point.x.round() as i32 - 1).to_string();
        let status = std::process::Command::new("timeout")
            .args([
                "1s",
                "xdotool",
                "windowfocus",
                &id,
                "mousemove",
                &previous_x,
                &y,
                "mousemove",
                &x,
                &y,
            ])
            .status()?;
        if !status.success() {
            return Err(format!("I09 native X11 pointer move failed ({status})").into());
        }
        Ok(())
    })?
    .ok_or_else(|| "I09 Winit window is not available for pointer motion".into())
}

pub(super) fn press_pointer_button(button: &str) -> Result {
    let status = std::process::Command::new("timeout")
        .args(["1s", "xdotool", "click", button])
        .status()?;
    if !status.success() {
        return Err(format!("I09 native X11 click failed ({status})").into());
    }
    Ok(())
}

pub(super) fn click(world: &mut World, point: Vec2, button: &str) -> Result {
    with_window(world, |window| {
        let origin = window.inner_position()?;
        let x = (origin.x + point.x.round() as i32).to_string();
        let y = (origin.y + point.y.round() as i32).to_string();
        let status = std::process::Command::new("timeout")
            .args(["1s", "xdotool", "mousemove", &x, &y, "click", button])
            .status()?;
        if !status.success() {
            return Err(format!("I09 native X11 input injection failed ({status})").into());
        }
        Ok(())
    })?
    .ok_or_else(|| "I09 Winit window is not available for input".into())
}

pub(super) fn observe(
    world: &mut World,
    index: usize,
    expected: &ChairTexture,
    alternate: &ChairTexture,
) -> Result<Option<Instant>> {
    if !active_world_camera(world) {
        return Ok(None);
    }
    let samples = chair_samples(world, index, expected, alternate)?;
    let Some((size, rgba)) = with_window(world, desktop_pixels)? else {
        return Ok(None);
    };
    Ok(matches_samples(&samples, |point| read_pixel(size, &rgba, point)).then(Instant::now))
}

pub(super) fn diagnostic(
    world: &mut World,
    index: usize,
    expected: &ChairTexture,
    alternate: &ChairTexture,
) -> Result<String> {
    let active = active_world_camera(world);
    let samples = chair_samples(world, index, expected, alternate)?;
    let Some((size, pixels)) = with_window(world, desktop_pixels)? else {
        return Ok(format!("camera_active={active}; native window missing"));
    };
    let read = |point| read_pixel(size, &pixels, point);
    let matched = samples
        .iter()
        .filter(|&&(point, color)| matches_pixel(color, read(point)))
        .count();
    let mismatch = samples.iter().find_map(|&(point, color)| {
        let actual = read(point);
        (!matches_pixel(color, actual)).then_some((point, color, actual))
    });
    Ok(format!(
        "camera_active={active}; desktop={size:?}; matches={matched}/{}; first_mismatch={mismatch:?}",
        samples.len()
    ))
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
        #[derive(Resource, Default)]
        struct NativeClick(u32);

        fn record_click(
            mut events: MessageReader<bevy::winit::RawWinitWindowEvent>,
            mut received: ResMut<NativeClick>,
        ) {
            received.0 += events
                .read()
                .filter(|event| {
                    matches!(
                        event.event,
                        winit::event::WindowEvent::MouseInput {
                            state: winit::event::ElementState::Pressed,
                            button: winit::event::MouseButton::Left,
                            ..
                        }
                    )
                })
                .count() as u32;
        }
        app.init_resource::<NativeClick>()
            .add_systems(Update, record_click);
        let start = Instant::now();
        let mut hidden = false;
        let mut sent_clicks = 0;
        let result = std::sync::Arc::new(std::sync::Mutex::new(None));
        let output = result.clone();
        app.add_systems(Last, move |world: &mut World| {
            let check = (|| -> Result<Option<()>> {
                if start.elapsed() >= Duration::from_secs(5) {
                    return Err("I09 Winit desktop regression reached its deadline".into());
                }
                if !active_world_camera(world) {
                    return Ok(None);
                }
                let viewport = *world.resource::<WorldViewport>();
                let center = viewport.origin + viewport.size / 2;
                let Some((size, rgba)) = with_window(world, desktop_pixels)? else {
                    return Ok(None);
                };
                let matches = matches_pixel([144, 30, 55], read_pixel(size, &rgba, center));
                if hidden && !matches {
                    return Ok(Some(()));
                }
                if sent_clicks < 2 && matches && world.resource::<NativeClick>().0 == sent_clicks {
                    click(world, center.as_vec2(), "1")?;
                    sent_clicks += 1;
                }
                if !hidden && matches && world.resource::<NativeClick>().0 == 2 {
                    with_window(world, |window| {
                        window.set_visible(false);
                        Ok(())
                    })?;
                    hidden = true;
                }
                Ok(None)
            })();
            match check {
                Ok(None) => {}
                result => {
                    if let Ok(mut output) = output.lock() {
                        *output = Some(result.map(|_| ()).map_err(|error| error.to_string()));
                    }
                    world.write_message(AppExit::Success);
                }
            }
        });
        app.run();
        result
            .lock()
            .map_err(|_| "I09 result lock")?
            .take()
            .ok_or("I09 Winit runner exited without a result")?
            .map_err(Into::into)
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
