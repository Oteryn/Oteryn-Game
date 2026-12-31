//! A direct projection of the existing Scene's ordered quads; no offline world.
use super::{game_ui::viewport::WorldViewport, owner::HostOwner};
use bevy::camera::visibility::RenderLayers;
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    window::PrimaryWindow,
};
use oteryn_renderer::{AtlasImage, QuadInstance, lighting::QuadLayer};

#[cfg(test)]
mod palette_tests;
pub(super) mod picture;
pub(super) mod smooth;
#[cfg(test)]
mod tests;
pub(super) mod typing;
#[cfg(test)]
mod typing_tests;

#[derive(Resource, Default)]
pub(super) struct SceneCache {
    smooth: smooth::Cache,
    atlas: Option<AtlasImage>,
    image: Option<Handle<Image>>,
    entities: Vec<Entity>,
    floor_alpha: std::collections::BTreeMap<i16, f32>,
    fade_center: Option<(i32, i32, i16)>,
}
impl SceneCache {
    fn update_fade_center(&mut self, center: (i32, i32, i16)) {
        // On integer tiles the longest offset below three on both axes is
        // (2, 2), still shorter than three. Avoid squaring large coordinates.
        if self.fade_center.replace(center).is_none_or(|(x, y, z)| {
            z != center.2 || x.abs_diff(center.0) >= 3 || y.abs_diff(center.1) >= 3
        }) {
            self.floor_alpha.clear();
        }
    }

    pub(crate) fn atlas_image(&self) -> Option<&Handle<Image>> {
        self.image.as_ref()
    }
}
#[derive(Component)]
pub(super) struct WorldQuad;

pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut cache: ResMut<SceneCache>,
    (viewport, time, picture): (
        Res<WorldViewport>,
        Res<Time>,
        Option<Res<picture::MapPicture>>,
    ),
    (mut images, mut mesh_assets): (ResMut<Assets<Image>>, smooth::MeshAssets),
    mut quads: Query<(&mut Sprite, &mut Transform, &mut RenderLayers), With<WorldQuad>>,
) {
    let Some(play) = &owner.play else {
        cache.smooth.hide(&mut commands);
        for entity in cache.entities.drain(..) {
            commands.entity(entity).despawn();
        }
        cache.floor_alpha.clear();
        cache.fade_center = None;
        return;
    };
    let Ok(window) = window.single() else {
        return;
    };
    let scene = play.view.scene();
    if cache.atlas.as_ref() != Some(scene.atlas()) {
        cache.smooth.invalidate_atlas();
        let atlas = scene.atlas();
        let image = Image::new(
            Extent3d {
                width: atlas.width(),
                height: atlas.height(),
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            atlas.rgba().to_vec(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        if let Some(handle) = &cache.image {
            if let Some(mut existing) = images.get_mut(handle) {
                *existing = image;
            }
        } else {
            cache.image = Some(images.add(image));
        }
        cache.atlas = Some(atlas.clone());
    }
    let Some(image) = cache.image.clone() else {
        return;
    };
    let scene_size = scene.view().viewport_px();
    let size = if viewport.size.x > 0 {
        viewport.size.as_vec2()
    } else {
        Vec2::new(
            window.physical_width() as f32,
            window.physical_height() as f32,
        )
    };
    let offset = ((size - Vec2::new(scene_size.0 as f32, scene_size.1 as f32)) * 0.5).floor();
    let minimap_range = scene.minimap_quad_range();
    let tile_count = scene.tiles().instances().len();
    let camera = play
        .view
        .camera_offset(std::time::Instant::now())
        .map_or(Vec2::ZERO, Vec2::from);
    let player_quads = scene.player_quads();
    cache.update_fade_center(play.view.map_center());
    cache.floor_alpha.retain(|floor, _| {
        scene
            .floor_quad_ranges()
            .iter()
            .any(|(_, current)| current == floor)
    });
    for (_, floor) in scene.floor_quad_ranges() {
        let visible = *floor >= scene.first_visible_floor();
        let alpha = cache
            .floor_alpha
            .entry(*floor)
            .or_insert(if visible { 1.0 } else { 0.0 });
        *alpha = crate::scene::floor_lighting::fade_alpha(*alpha, visible, time.delta_secs());
    }
    let lighting = &scene.sprites().lighting;
    let hud_quads = &scene.native_hud_quads;
    let shared_frontend = play.link.uses_shared_frontend();
    let SceneCache {
        floor_alpha,
        entities,
        smooth,
        ..
    } = &mut *cache;
    // Scene tiles only clear the 15 x 11 playfield to BLACK_CELL. World objects,
    // floors and effects are separate overlays with their own source indices.
    // The client always draws in batches: Direct3D 12 shows only one of several Bevy sprites, so
    // the map must not turn into sprites when no lamp is in sight.
    let smooth_enabled = picture.is_some() || !lighting.sources.is_empty();
    let solid_map = shared_frontend;
    // These are drawn on the picture of the map, everything after them on the window.
    let picture_end = if shared_frontend && picture.is_some() {
        tile_count + scene.map_quads()
    } else {
        0
    };
    let ordered = scene
        .tiles()
        .instances()
        .iter()
        .take(if solid_map { 1 } else { tile_count })
        .enumerate()
        .map(|(i, q)| (i, q, 1.0, false, i, QuadLayer::Terrain))
        .chain(
            scene
                .sprites()
                .instances()
                .iter()
                .enumerate()
                .filter(|(i, _)| !shared_frontend || !hud_quads.contains(i))
                .map(|(i, q)| {
                    let minimap = minimap_range.contains(&i);
                    let fade = scene
                        .floor_quad_ranges()
                        .iter()
                        .find(|(range, _)| range.contains(&i))
                        .and_then(|(_, floor)| floor_alpha.get(floor))
                        .copied()
                        .unwrap_or(1.0);
                    (tile_count + i, q, fade, minimap, i, QuadLayer::Overlay)
                }),
        );
    if !smooth_enabled {
        smooth.hide(&mut commands);
    }
    let mut count = 0;
    for (index, quad, fade, minimap, source_index, source_layer) in ordered {
        let quad = &inside_cell(quad, scene.atlas());
        let follows_player = camera != Vec2::ZERO
            && !minimap
            && index >= tile_count
            && player_quads
                .iter()
                .any(|range| range.contains(&(index - tile_count)));
        let (scale, size, offset, clip_size) = if minimap {
            use super::game_ui::shared::{
                MINIMAP_SIZE as SIZE, MINIMAP_TARGET_SIZE as TARGET_SIZE,
            };
            let clip = if quad.position[1] >= crate::scene::Scene::MINIMAP_CAPTION_TOP as f32 {
                TARGET_SIZE
            } else {
                SIZE
            };
            (1., TARGET_SIZE.as_vec2(), Vec2::ZERO, clip.as_vec2())
        } else {
            (
                window.scale_factor(),
                size,
                offset,
                Vec2::new(scene_size.0 as f32, scene_size.1 as f32),
            )
        };
        let viewport = QuadViewport {
            scale,
            size,
            offset,
            clip_size,
            // The camera follows the player's step: the map slides, the player stays. The black
            // backdrop stays too, so it covers the edge that the map slides away from.
            scroll: if minimap || follows_player || index < tile_count {
                Vec2::ZERO
            } else {
                camera
            },
        };
        let solid = solid_map && index < tile_count;
        if solid && picture_end > 0 {
            // The camera of the picture clears it to this colour.
            continue;
        }
        let layer = if minimap {
            2
        } else if index < picture_end {
            picture::LAYER
        } else {
            1
        };
        if smooth_enabled && !solid {
            smooth.queue(
                layer,
                smooth::Input {
                    quad: *quad,
                    fade,
                    order: index,
                    source_index,
                    source_layer,
                    viewport,
                },
            );
            continue;
        }
        let (sprite, transform) = if solid {
            let extent = viewport.clip_size;
            let center = offset + (extent - size) * 0.5;
            (
                Sprite::from_color(
                    void_colour(play.view.floor(), lighting.ambient),
                    extent / scale,
                ),
                Transform::from_xyz(center.x / scale, -center.y / scale, -1.),
            )
        } else {
            let mut tint = if minimap {
                [1.; 4]
            } else {
                lighting.quad_tint(quad, source_index, source_layer)
            };
            tint[3] *= fade;
            let Some(projected) = project_quad(quad, tint, index, &image, scene.atlas(), viewport)
            else {
                continue;
            };
            projected
        };
        let layer = RenderLayers::layer(layer);
        if let Some(entity) = entities.get(count) {
            if let Ok((mut old_sprite, mut old_transform, mut old_layer)) = quads.get_mut(*entity) {
                if *old_layer != layer {
                    *old_layer = layer.clone();
                }
                if *old_sprite != sprite {
                    *old_sprite = sprite;
                }
                if *old_transform != transform {
                    *old_transform = transform;
                }
            }
        } else {
            entities.push(commands.spawn((sprite, transform, WorldQuad, layer)).id());
        }
        count += 1;
    }
    if smooth_enabled {
        smooth.draw(
            &mut commands,
            &mut mesh_assets,
            &image,
            scene.atlas(),
            lighting,
            camera,
        );
    }
    for entity in entities.drain(count..) {
        commands.entity(entity).despawn();
    }
}
/// Where the map has no tile there is sea on the surface and nothing on the other floors. A live
/// map view is on the native floor -7, one without a map on the legacy floor 7.
fn void_colour(floor: i16, ambient: [u8; 3]) -> Color {
    if floor.unsigned_abs() != oteryn_session::world_map::SURFACE_FLOOR.unsigned_abs() {
        return Color::BLACK;
    }
    let sea = Color::srgb_u8(0x27, 0x4C, 0xA5).to_linear();
    let [red, green, blue] = ambient.map(|level| f32::from(level) / 255.);
    Color::linear_rgb(sea.red * red, sea.green * green, sea.blue * blue)
}
/// Atlas cells touch each other. At a zoom with fractions, a screen pixel on the edge of a quad
/// can sample exactly on the border and take the neighbouring cell, which draws a stray line.
fn inside_cell(quad: &QuadInstance, atlas: &AtlasImage) -> QuadInstance {
    const INSET: f32 = 1. / 64.;
    let mut quad = *quad;
    let [u0, v0, u1, v1] = &mut quad.uv;
    for (low, high, texels) in [(u0, u1, atlas.width()), (v0, v1, atlas.height())] {
        let texel = (texels as f32).recip();
        if *high - *low >= texel {
            *low += texel * INSET;
            *high -= texel * INSET;
        }
    }
    quad
}
#[derive(Clone, Copy, PartialEq)]
struct QuadViewport {
    scale: f32,
    size: Vec2,
    offset: Vec2,
    clip_size: Vec2,
    scroll: Vec2,
}
fn project_quad(
    quad: &QuadInstance,
    tint: [f32; 4],
    order: usize,
    image: &Handle<Image>,
    atlas: &AtlasImage,
    viewport: QuadViewport,
) -> Option<(Sprite, Transform)> {
    let QuadViewport {
        scale,
        size: viewport_size,
        offset,
        clip_size,
        scroll,
    } = viewport;
    let [x, y] = (Vec2::from(quad.position) + scroll).into();
    let [w, h] = quad.size;
    let [u0, v0, u1, v1] = quad.uv;
    let start = Vec2::new(x, y).max(Vec2::ZERO);
    let end = Vec2::new(x + w, y + h).min(clip_size);
    let visible = end - start;
    if !visible.cmpgt(Vec2::ZERO).all() {
        return None;
    }
    // Crop atlas sampling with the geometry so edge artwork is not stretched.
    let uv_start = Vec2::new(u0, v0)
        + Vec2::new(u1 - u0, v1 - v0) * (start - Vec2::new(x, y)) / Vec2::new(w, h);
    let uv_end =
        Vec2::new(u0, v0) + Vec2::new(u1 - u0, v1 - v0) * (end - Vec2::new(x, y)) / Vec2::new(w, h);
    let (x, y, w, h) = (start.x, start.y, visible.x, visible.y);
    let mut sprite = Sprite {
        image: image.clone(),
        color: Color::linear_rgba(tint[0], tint[1], tint[2], tint[3]),
        rect: Some(Rect::new(
            uv_start.x * atlas.width() as f32,
            uv_start.y * atlas.height() as f32,
            uv_end.x * atlas.width() as f32,
            uv_end.y * atlas.height() as f32,
        )),
        custom_size: Some(Vec2::new(w / scale, h / scale)),
        ..default()
    };
    // Palette primitives sample a single texel, independently of their geometry.
    // Bevy source rectangles need area; use a solid sprite to preserve constant
    // sampling without stretching neighbouring palette colours into the quad.
    if u0 == u1 && v0 == v1 {
        let x = (u0 * atlas.width() as f32)
            .floor()
            .clamp(0., atlas.width() as f32 - 1.) as usize;
        let y = (v0 * atlas.height() as f32)
            .floor()
            .clamp(0., atlas.height() as f32 - 1.) as usize;
        let at = (y * atlas.width() as usize + x) * 4;
        let rgba = atlas.rgba().get(at..at + 4)?;
        let color = Color::srgba_u8(rgba[0], rgba[1], rgba[2], rgba[3]).to_linear();
        sprite = Sprite::from_color(
            Color::linear_rgba(
                color.red * tint[0],
                color.green * tint[1],
                color.blue * tint[2],
                color.alpha * tint[3],
            ),
            Vec2::new(w / scale, h / scale),
        );
    }
    let transform = Transform::from_xyz(
        (x + w / 2. + offset.x - viewport_size.x / 2.) / scale,
        (viewport_size.y / 2. - (y + h / 2. + offset.y)) / scale,
        order as f32 * 0.001,
    );
    Some((sprite, transform))
}
