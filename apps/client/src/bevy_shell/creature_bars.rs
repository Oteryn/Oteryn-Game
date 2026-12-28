//! World-camera bars retain exact OTClient colours instead of quantizing the UI atlas.
use super::{game_ui::viewport::WorldViewport, owner::HostOwner};
use crate::play::feature_0023_presentation::view::health_rgb;
use bevy::{camera::visibility::RenderLayers, prelude::*, window::PrimaryWindow};

use super::scene::smooth::Vertices;
use oteryn_renderer::{
    QuadInstance,
    lighting::{LightGridCache, QuadLayer, SceneLighting},
};

#[derive(Clone, Copy, PartialEq)]
struct Strip {
    corner: Vec2,
    size: Vec2,
    // Unscrolled map pixels, before DPI and viewport centring.
    at: Vec2,
    dimensions: Vec2,
    color: Color,
    mana: bool,
}
#[derive(Resource, Default)]
struct Batch {
    light: BarLight,
    pending: Vec<Strip>,
    drawn: Vec<Strip>,
    target: Option<(Entity, Handle<Mesh>)>,
}

// Only world light applies to the gauges. Palette UVs, per-floor sprite ranges
// and transient effect indices belong to the atlas batch, not to this mesh.
#[derive(Default)]
struct BarLight {
    scene: SceneLighting,
    grid: LightGridCache,
}
impl BarLight {
    fn sync(&mut self, world: &SceneLighting) -> bool {
        let scene = &mut self.scene;
        if scene.ambient == world.ambient
            && (world.ambient == [255; 3]
                || (scene.world_tile_px == world.world_tile_px
                    && scene.sources == world.sources
                    && scene.cover == world.cover))
        {
            return false;
        }
        scene.ambient = world.ambient;
        scene.world_tile_px = world.world_tile_px;
        scene.sources.clone_from(&world.sources);
        scene.cover.clone_from(&world.cover);
        self.grid.clear();
        true
    }

    fn emit(&mut self, vertices: &mut Vertices, strip: &Strip) {
        if strip.color == Color::BLACK || self.scene.ambient == [255; 3] {
            vertices.solid(strip.corner, strip.size, strip.color);
            return;
        }
        let quad = QuadInstance {
            position: strip.at.to_array(),
            size: strip.dimensions.to_array(),
            uv: [0.; 4],
        };
        let light = self.scene.prepare_quad(&quad, 0, QuadLayer::Terrain);
        let mut sample = |delta: Vec2| {
            let at = strip.at + strip.dimensions * delta;
            let tint = light.tint_with_grid(at.to_array(), Some(&mut self.grid));
            let mut color = strip.color.to_linear().to_f32_array();
            for i in 0..3 {
                color[i] *= tint[i];
            }
            color
        };
        // Same maximum horizontal spacing as the world mesh. Bar height is
        // only two UI pixels. Keep the unlit track and its original z order.
        let columns = if light.varies_in(quad.position, (strip.at + strip.dimensions).to_array()) {
            (strip.dimensions.x / 8.).ceil().max(1.) as usize
        } else {
            1
        };
        let mut left = [sample(Vec2::ZERO), sample(Vec2::Y)];
        for i in 0..columns {
            let x = (i + 1) as f32 / columns as f32;
            let right = [sample(Vec2::new(x, 0.)), sample(Vec2::new(x, 1.))];
            let size = Vec2::new(strip.size.x / columns as f32, strip.size.y);
            vertices.solid_gradient(
                strip.corner + Vec2::X * (i as f32 * size.x),
                size,
                [left[0], right[0], left[1], right[1]],
            );
            left = right;
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<WorldViewport>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .init_resource::<Batch>()
        .add_systems(Update, project.after(super::scene::project));
}

fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    viewport: Res<WorldViewport>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut batch: ResMut<Batch>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let mut lighting_changed = false;
    let Batch {
        light,
        pending,
        drawn,
        target,
    } = &mut *batch;
    pending.clear();
    if (owner.settings.preferences.creature_bars || owner.settings.preferences.hud_mana)
        && let Some(play) = &owner.play
    {
        let scene = play.view.scene();
        lighting_changed = light.sync(&scene.sprites().lighting);
        let camera = if light.scene.ambient != [255; 3] && !light.scene.sources.is_empty() {
            play.view
                .camera_offset(std::time::Instant::now())
                .map_or(Vec2::ZERO, Vec2::from)
        } else {
            Vec2::ZERO
        };
        let (width, height) = scene.view().viewport_px();
        let scene_size = Vec2::new(width as f32, height as f32);
        let size = if viewport.size.min_element() > 0 {
            viewport.size.as_vec2()
        } else {
            scene_size
        };
        let offset = ((size - scene_size) * 0.5).floor();
        let scale = windows.single().map_or(1., Window::scale_factor);
        let ui_scale = f32::from(owner.settings.preferences.interface_scale) / 100.;
        for bar in play.view.creature_health_bars() {
            let prefs = &owner.settings.preferences;
            let own_bars = prefs.player_hud_enabled && prefs.hud_bars;
            let health = prefs.creature_bars
                && if bar.own {
                    own_bars && prefs.hud_health
                } else {
                    prefs.other_hud_enabled && prefs.hud_other_health
                };
            let [r, g, b] = if bar.covered {
                [96; 3]
            } else {
                health_rgb(bar.health)
            };
            let mana = bar
                .own
                .then(|| play.link.actor_vitals())
                .flatten()
                .filter(|v| v.max_mana > 0 && own_bars && prefs.hud_mana);
            let gauges = [
                health.then_some((false, f32::from(bar.health) / 100., Color::srgb_u8(r, g, b))),
                mana.map(|v| {
                    (
                        true,
                        v.mana.min(v.max_mana) as f32 / v.max_mana as f32,
                        Color::srgb_u8(0, 0, 255),
                    )
                }),
            ];
            for (mana, fraction, fill) in gauges.into_iter().flatten() {
                for (inset, width, height, colour) in [
                    (0., bar.width, 4. * ui_scale, Color::BLACK),
                    (
                        ui_scale,
                        (bar.width - 2. * ui_scale).max(0.) * fraction,
                        2. * ui_scale,
                        fill,
                    ),
                ] {
                    let dimensions = Vec2::new(width, height);
                    let at = Vec2::from(bar.at)
                        + Vec2::splat(inset)
                        + Vec2::Y * if mana && health { 3. * ui_scale } else { 0. };
                    pending.push(Strip {
                        corner: (at + offset - size * 0.5) / scale,
                        size: dimensions / scale,
                        at: at - camera,
                        dimensions,
                        color: colour,
                        mana,
                    });
                }
            }
        }
    }
    if !lighting_changed && pending == drawn {
        return;
    }
    std::mem::swap(drawn, pending);
    if drawn.is_empty() {
        if let Some((entity, _)) = target {
            commands.entity(*entity).insert(Visibility::Hidden);
        }
        return;
    }
    // A single draw keeps track, fill, colour and placement together even
    // when several actors leave or change health in the same frame.
    let mut vertices = target
        .as_ref()
        .and_then(|(_, handle)| meshes.get_mut(handle))
        .map(|mut mesh| Vertices::recycle(&mut mesh))
        .unwrap_or_default();
    for strip in drawn.iter() {
        light.emit(&mut vertices, strip);
    }
    let mesh = vertices.mesh();
    if let Some((entity, handle)) = target {
        if let Some(mut existing) = meshes.get_mut(&*handle) {
            *existing = mesh;
        }
        if pending.is_empty() {
            commands.entity(*entity).insert(Visibility::Visible);
        }
    } else {
        let handle = meshes.add(mesh);
        let material = materials.add(ColorMaterial {
            alpha_mode: bevy::sprite_render::AlphaMode2d::Blend,
            ..default()
        });
        let entity = commands
            .spawn((
                Mesh2d(handle.clone()),
                MeshMaterial2d(material),
                Transform::from_xyz(0., 0., 101.),
                RenderLayers::layer(1),
                bevy::camera::visibility::NoFrustumCulling,
            ))
            .id();
        *target = Some((entity, handle));
    }
}

#[cfg(test)]
mod tests;
