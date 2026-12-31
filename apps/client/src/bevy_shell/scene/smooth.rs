//! Bounded 8-pixel light sampling with GPU interpolation, batched by camera layer.
use super::*;
use bevy::{ecs::system::SystemParam, mesh::PrimitiveTopology};
use oteryn_renderer::lighting::SceneLighting;

#[derive(SystemParam)]
pub(in crate::bevy_shell) struct MeshAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<ColorMaterial>>,
}
/// Retain the exact inputs instead of using a hash or assuming server ticks
/// cover local changes such as camera interpolation and floor fades.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Input {
    pub(super) quad: QuadInstance,
    pub(super) fade: f32,
    pub(super) order: usize,
    pub(super) source_index: usize,
    pub(super) source_layer: QuadLayer,
    pub(super) viewport: QuadViewport,
}
/// What a test sees of a quad.
#[cfg(test)]
pub(super) struct DrawnQuad {
    pub(super) centre: Vec3,
    pub(super) size: Vec2,
    pub(super) colour: LinearRgba,
}
#[derive(Default)]
pub(super) struct Cache {
    batches: Vec<(Entity, Handle<Mesh>)>,
    material: Option<Handle<ColorMaterial>>,
    /// By camera layer: the window, the minimap and the picture of the map.
    pending: [Vec<Input>; 3],
    drawn: [Vec<Input>; 3],
    world_light: Option<(SceneLighting, Vec2)>,
    visible: bool,
    rebind: u8,
    samples: Samples,
}
impl Cache {
    pub(super) fn invalidate_atlas(&mut self) {
        self.world_light = None;
        self.drawn.iter_mut().for_each(Vec::clear);
        self.rebind = 2;
    }
    pub(super) fn queue(&mut self, layer: usize, input: Input) {
        self.pending[layer - 1].push(input);
    }
    /// The unlit quads on a camera layer, as they are drawn.
    #[cfg(test)]
    pub(super) fn quads(&self, meshes: &Assets<Mesh>, layer: usize) -> Vec<DrawnQuad> {
        use bevy::mesh::VertexAttributeValues::Float32x4;
        let Some(mesh) = self
            .batches
            .get(layer - 1)
            .and_then(|(_, handle)| meshes.get(handle))
        else {
            return Vec::new();
        };
        let (Some(corners), Some(Float32x4(colours))) = (
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                .and_then(|positions| positions.as_float3()),
            mesh.attribute(Mesh::ATTRIBUTE_COLOR),
        ) else {
            return Vec::new();
        };
        let quads = corners
            .as_chunks::<4>()
            .0
            .iter()
            .zip(colours.as_chunks::<4>().0);
        quads
            .map(|(corners, colours)| {
                let (first, last) = (Vec3::from(corners[0]), Vec3::from(corners[3]));
                DrawnQuad {
                    centre: (first + last) * 0.5,
                    size: (last - first).truncate().abs(),
                    colour: LinearRgba::from_f32_array(colours[0]),
                }
            })
            .collect()
    }
    pub fn hide(&mut self, commands: &mut Commands) {
        if self.visible {
            for (entity, _) in &self.batches {
                commands.entity(*entity).insert(Visibility::Hidden);
            }
            self.visible = false;
        }
    }

    pub fn draw(
        &mut self,
        commands: &mut Commands,
        assets: &mut MeshAssets,
        image: &Handle<Image>,
        atlas: &AtlasImage,
        lighting: &SceneLighting,
        camera: Vec2,
    ) {
        let (meshes, materials) = (&mut assets.meshes, &mut assets.materials);
        let material = self.material.get_or_insert_with(|| {
            materials.add(ColorMaterial {
                texture: Some(image.clone()),
                alpha_mode: bevy::sprite_render::AlphaMode2d::Blend,
                ..default()
            })
        });
        // Refresh on atlas replacement and the following lit frame, even when
        // the replacement happened in daylight and mesh rendering was hidden.
        if self.rebind > 0 {
            if let Some(mut material) = materials.get_mut(&*material) {
                material.texture = Some(image.clone());
            }
            self.rebind -= 1;
        }
        let light_changed = self
            .world_light
            .as_ref()
            .is_none_or(|(old, scroll)| old != lighting || *scroll != camera);
        if self
            .world_light
            .as_ref()
            .is_none_or(|(old, _)| old != lighting)
        {
            self.samples.clear();
        }
        if light_changed {
            self.world_light = Some((lighting.clone(), camera));
        }
        for index in 0..3 {
            let minimap = index == 1;
            let inputs = &mut self.pending[index];
            if index == 2 && inputs.is_empty() && self.batches.len() == 2 {
                // The map is not a picture here.
                continue;
            }
            if self.visible
                && self.rebind == 0
                && (minimap || !light_changed)
                && self.drawn[index] == *inputs
            {
                inputs.clear();
                continue;
            }
            let mut vertices = self
                .batches
                .get(index)
                .and_then(|(_, handle)| meshes.get_mut(handle))
                .map(|mut mesh| Vertices::recycle(&mut mesh))
                .unwrap_or_default();
            for input in inputs.iter() {
                let viewport = input.viewport;
                let origin = Vec2::from(input.quad.position) + viewport.scroll;
                let start = origin.max(Vec2::ZERO);
                let end = (origin + Vec2::from(input.quad.size)).min(viewport.clip_size);
                let size = end - start;
                if !size.cmpgt(Vec2::ZERO).all() {
                    continue;
                }
                let [u, v, s, t] = input.quad.uv;
                let alpha = if u == s && v == t {
                    let x = (u * atlas.width() as f32)
                        .floor()
                        .clamp(0., atlas.width() as f32 - 1.) as usize;
                    let y = (v * atlas.height() as f32)
                        .floor()
                        .clamp(0., atlas.height() as f32 - 1.) as usize;
                    let Some(a) = atlas.rgba().get((y * atlas.width() as usize + x) * 4 + 3) else {
                        continue;
                    };
                    f32::from(*a) / 255. * input.fade
                } else {
                    input.fade
                };
                let center = start + size * 0.5 + viewport.offset;
                let translation = Vec3::new(
                    (center.x - viewport.size.x * 0.5) / viewport.scale,
                    (viewport.size.y * 0.5 - center.y) / viewport.scale,
                    input.order as f32 * 0.001,
                );
                vertices.emit(
                    lighting,
                    &input.quad,
                    input.source_index,
                    input.source_layer,
                    (alpha, translation, viewport),
                    (!minimap).then_some(camera),
                    &mut self.samples,
                );
            }
            std::mem::swap(inputs, &mut self.drawn[index]);
            inputs.clear();
            let mesh = vertices.mesh();
            if let Some((_, handle)) = self.batches.get(index) {
                if let Some(mut existing) = meshes.get_mut(handle) {
                    *existing = mesh;
                }
                if !self.visible {
                    commands
                        .entity(self.batches[index].0)
                        .insert(Visibility::Visible);
                }
            } else {
                let handle = meshes.add(mesh);
                let entity = commands
                    .spawn((
                        Mesh2d(handle.clone()),
                        MeshMaterial2d(material.clone()),
                        Transform::default(),
                        RenderLayers::layer(index + 1),
                        bevy::camera::visibility::NoFrustumCulling,
                    ))
                    .id();
                self.batches.push((entity, handle));
            }
        }
        self.visible = true;
    }
}

/// Bevy prepares the image and the material that binds it in no fixed order, so a grown atlas
/// could show its old texture for one frame. The empty system puts the image first.
pub(in crate::bevy_shell) fn install(app: &mut App) {
    use bevy::render::{
        Render, RenderApp, erased_render_asset::prepare_erased_assets,
        render_asset::prepare_assets, texture::GpuImage,
    };
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(
            Render,
            (|| {})
                .after(prepare_assets::<GpuImage>)
                .before(prepare_erased_assets::<MeshMaterial2d<ColorMaterial>>),
        );
    }
}

// Only non-emissive variable lighting reaches this cache. Matches require
// exact world coordinates, brightness and opacity. Hash conflicts just evict.
#[derive(Default)]
struct Samples(
    Vec<([f32; 4], [f32; 4])>,
    oteryn_renderer::lighting::LightGridCache,
);
impl Samples {
    fn clear(&mut self) {
        self.0.clear();
        self.1.clear();
    }
    fn sample(
        &mut self,
        light: &oteryn_renderer::lighting::QuadLighting<'_>,
        p: [f32; 2],
    ) -> [f32; 4] {
        if self.0.is_empty() {
            self.0.resize(16384, ([f32::NAN; 4], [0.; 4]));
        }
        let [brightness, alpha] = light.vertex_parameters();
        let k = [p[0], p[1], brightness, alpha];
        let h = p[0].to_bits().wrapping_mul(0x9e3779b9) ^ p[1].to_bits().wrapping_mul(0x85ebca6b);
        let slot = &mut self.0[(h >> 18) as usize];
        if slot.0 != k {
            *slot = (k, light.tint_with_grid(p, Some(&mut self.1)));
        }
        slot.1
    }
}

#[derive(Default)]
pub(in crate::bevy_shell) struct Vertices {
    positions: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}
impl Vertices {
    /// These meshes retain their CPU attributes. Reuse their allocations on
    /// dirty frames without keeping a second copy of the large vertex arrays.
    pub(in crate::bevy_shell) fn recycle(mesh: &mut Mesh) -> Self {
        use bevy::mesh::{Indices, VertexAttributeValues::*};
        let mut v = Self::default();
        if let Some(Float32x3(mut a)) = mesh.remove_attribute(Mesh::ATTRIBUTE_POSITION) {
            a.clear();
            v.positions = a;
        }
        if let Some(Float32x2(mut a)) = mesh.remove_attribute(Mesh::ATTRIBUTE_UV_0) {
            a.clear();
            v.uv = a;
        }
        if let Some(Float32x4(mut a)) = mesh.remove_attribute(Mesh::ATTRIBUTE_COLOR) {
            a.clear();
            v.colors = a;
        }
        if let Some(Indices::U32(mut a)) = mesh.remove_indices() {
            a.clear();
            v.indices = a;
        }
        v
    }
    /// `light_scroll` is the scroll of the world coordinates that the lights use, also for a
    /// quad which itself does not scroll. `None` leaves the quad unlit.
    #[cfg(test)]
    pub(super) fn push(
        &mut self,
        lighting: &SceneLighting,
        quad: &QuadInstance,
        index: usize,
        layer: QuadLayer,
        projection: (&Sprite, Transform, QuadViewport),
        light_scroll: Option<Vec2>,
    ) {
        let (sprite, transform, viewport) = projection;
        self.emit(
            lighting,
            quad,
            index,
            layer,
            (sprite.color.alpha(), transform.translation, viewport),
            light_scroll,
            &mut Samples::default(),
        );
    }
    #[allow(clippy::too_many_arguments)]
    fn emit(
        &mut self,
        lighting: &SceneLighting,
        quad: &QuadInstance,
        index: usize,
        layer: QuadLayer,
        projection: (f32, Vec3, QuadViewport),
        light_scroll: Option<Vec2>,
        samples: &mut Samples,
    ) {
        let (alpha, translation, viewport) = projection;
        let origin = Vec2::from(quad.position) + viewport.scroll;
        let start = origin.max(Vec2::ZERO);
        let end = (origin + Vec2::from(quad.size)).min(viewport.clip_size);
        let size = end - start;
        let prepared =
            light_scroll.map(|scroll| (lighting.prepare_quad(quad, index, layer), scroll));
        let constant = match &prepared {
            None => Some([1.; 4]),
            Some((light, scroll)) => {
                let min = (start - *scroll).to_array();
                let max = (end - *scroll).to_array();
                (!light.varies_in(min, max)).then(|| light.tint_at(min))
            }
        };
        let (columns, rows) = if constant.is_some() {
            (1, 1)
        } else {
            ((size.x / 8.).ceil() as usize, (size.y / 8.).ceil() as usize)
        };
        // Crop UVs with screen geometry; constant palette UVs stay constant.
        let uv_start = Vec2::from_slice(&quad.uv[..2]);
        let uv_size = Vec2::new(quad.uv[2] - quad.uv[0], quad.uv[3] - quad.uv[1]);
        // The sprite carries floor fade and palette alpha. Painter-order
        // opacity comes from the same prepared light as the vertex RGB.

        let base = self.positions.len() as u32;
        for row in 0..=rows {
            for column in 0..=columns {
                let fraction = Vec2::new(column as f32 / columns as f32, row as f32 / rows as f32);
                let drawn = start + size * fraction;
                let unscrolled = drawn - viewport.scroll;
                let local = (fraction - Vec2::splat(0.5)) * size / viewport.scale;
                self.positions
                    .push((translation + Vec3::new(local.x, -local.y, 0.)).to_array());
                self.uv.push(
                    (uv_start
                        + uv_size * (unscrolled - Vec2::from(quad.position))
                            / Vec2::from(quad.size))
                    .to_array(),
                );
                let mut tint = match (&prepared, constant) {
                    (_, Some(tint)) => tint,
                    (Some((light, scroll)), None) => {
                        samples.sample(light, (drawn - *scroll).to_array())
                    }
                    (None, None) => [1.; 4],
                };
                tint[3] *= alpha;
                self.colors.push(tint);
            }
        }
        let stride = (columns + 1) as u32;
        for row in 0..rows {
            for column in 0..columns {
                let top = base + (row * (columns + 1) + column) as u32;
                self.indices.extend([
                    top,
                    top + stride,
                    top + 1,
                    top + 1,
                    top + stride,
                    top + stride + 1,
                ]);
            }
        }
    }

    pub(in crate::bevy_shell) fn solid(&mut self, corner: Vec2, size: Vec2, color: Color) {
        self.solid_gradient(corner, size, [color.to_linear().to_f32_array(); 4]);
    }

    pub(in crate::bevy_shell) fn solid_gradient(
        &mut self,
        corner: Vec2,
        size: Vec2,
        colors: [[f32; 4]; 4],
    ) {
        let i = self.positions.len() as u32;
        for delta in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
            let at = corner + delta * size;
            self.positions.push([at.x, -at.y, 0.]);
        }
        self.uv.extend([[0., 0.]; 4]);
        self.colors.extend(colors);
        self.indices.extend([i, i + 2, i + 1, i + 1, i + 2, i + 3]);
    }

    pub(in crate::bevy_shell) fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(bevy::mesh::Indices::U32(self.indices))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_renderer::lighting::PointLight;

    #[test]
    fn cached_tint_matches_direct_sampling() {
        let mut scene = SceneLighting {
            ambient: [64, 32, 12],
            sources: vec![PointLight {
                floor: 0,
                position: [8., 8.],
                radius: 32.,
                color: [255, 202, 198],
            }],
            opacity: vec![(1..2, 50)],
            dimmed: vec![(2..3, 25)],
            ..default()
        };
        let quad = QuadInstance {
            position: [0.; 2],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let mut samples = Samples::default();
        for (tile, level) in [(None, 255), (None, 128), (Some(16.), 255), (Some(16.), 128)] {
            scene.world_tile_px = tile;
            scene.sources[0].color[0] = level;
            samples.clear();
            for index in [0, 0, 1, 2, 0] {
                let light = scene.prepare_quad(&quad, index, QuadLayer::Overlay);
                for p in [[8., 8.], [2.5, 4.], [1032., 8.], [7., 8.], [8., 8.]] {
                    assert_eq!(samples.sample(&light, p), light.tint_at(p));
                }
            }
        }
    }

    #[test]
    fn ambient_dominates_outer_part_of_a_light_radius() {
        let lighting = SceneLighting {
            ambient: [128; 3],
            sources: vec![PointLight {
                floor: 0,
                position: [0.; 2],
                radius: 100.,
                color: [255, 0, 0],
            }],
            ..default()
        };
        let quad = QuadInstance {
            position: [55., 0.],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let light = lighting.prepare_quad(&quad, 0, QuadLayer::Terrain);
        assert!(!light.varies_in([55., 0.], [87., 32.]));
        assert_eq!(light.tint_at([55., 0.]), light.tint_at([87., 32.]));
        assert!(light.varies_in([49., 0.], [81., 32.]));
    }

    #[test]
    fn distant_light_keeps_one_quad_with_dimmed_corners() -> Result<(), Box<dyn std::error::Error>>
    {
        let lighting = SceneLighting {
            ambient: [64; 3],
            sources: vec![PointLight {
                floor: 0,
                position: [128.; 2],
                radius: 32.,
                color: [255; 3],
            }],
            dimmed: vec![(0..1, 25)],
            opacity: vec![(0..1, 50)],
            ..default()
        };
        let quad = QuadInstance {
            position: [0.; 2],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let viewport = QuadViewport {
            scale: 1.,
            size: Vec2::splat(32.),
            offset: Vec2::ZERO,
            clip_size: Vec2::splat(32.),
            scroll: Vec2::ZERO,
        };
        let tint = lighting.quad_tint(&quad, 0, QuadLayer::Overlay);
        let atlas = AtlasImage::new(1, 1, 1, vec![255; 4])?;
        let (sprite, transform) =
            project_quad(&quad, [1.; 4], 0, &Handle::default(), &atlas, viewport)
                .ok_or("visible quad")?;
        let mut vertices = Vertices::default();
        vertices.push(
            &lighting,
            &quad,
            0,
            QuadLayer::Overlay,
            (&sprite, transform, viewport),
            Some(Vec2::ZERO),
        );
        assert_eq!(vertices.colors, vec![tint; 4]);
        assert_eq!(vertices.indices.len(), 6);
        assert_eq!(vertices.uv, vec![[0., 0.], [1., 0.], [0., 1.], [1., 1.]]);
        Ok(())
    }

    #[test]
    fn scrolled_smooth_mesh_crops_uvs_and_samples_light_in_world_coordinates()
    -> Result<(), Box<dyn std::error::Error>> {
        let quad = QuadInstance {
            position: [-8., 0.],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let viewport = QuadViewport {
            scale: 1.,
            size: Vec2::splat(64.),
            offset: Vec2::ZERO,
            clip_size: Vec2::splat(32.),
            scroll: Vec2::new(16., -8.),
        };
        let lighting = SceneLighting {
            ambient: [0; 3],
            sources: vec![PointLight {
                floor: 0,
                position: [0., 16.],
                radius: 64.,
                color: [255; 3],
            }],
            ..default()
        };
        let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
        let (sprite, transform) =
            project_quad(&quad, [1.; 4], 0, &Handle::default(), &atlas, viewport)
                .ok_or("visible quad")?;
        let mut vertices = Vertices::default();
        vertices.push(
            &lighting,
            &quad,
            0,
            QuadLayer::Overlay,
            (&sprite, transform, viewport),
            Some(viewport.scroll),
        );
        assert_eq!(vertices.positions.len(), 16);
        assert_eq!(vertices.uv.first(), Some(&[0., 0.25]));
        assert_eq!(vertices.uv.last(), Some(&[0.75, 1.]));
        for (position, color) in vertices.positions.iter().zip(&vertices.colors) {
            let screen = Vec2::new(position[0] + 32., 32. - position[1]);
            assert!((8. ..=32.).contains(&screen.x));
            assert!((0. ..=24.).contains(&screen.y));
            assert_eq!(
                *color,
                lighting.quad_tint_at(
                    &quad,
                    0,
                    QuadLayer::Overlay,
                    (screen - viewport.scroll).to_array(),
                )
            );
        }
        Ok(())
    }

    #[test]
    fn clipped_world_mesh_interpolates_light_and_preserves_uv_order_and_fade()
    -> Result<(), Box<dyn std::error::Error>> {
        let quad = QuadInstance {
            position: [-8., 0.],
            size: [32.; 2],
            uv: [0., 0., 1., 1.],
        };
        let lighting = SceneLighting {
            ambient: [0; 3],
            sources: vec![PointLight {
                floor: 0,
                position: [0., 16.],
                radius: 64.,
                color: [255; 3],
            }],
            opacity: vec![(0..1, 50)],
            ..default()
        };
        let viewport = QuadViewport {
            scale: 2.,
            size: Vec2::splat(64.),
            offset: Vec2::splat(8.),
            clip_size: Vec2::splat(32.),
            scroll: Vec2::ZERO,
        };
        let atlas = AtlasImage::new(32, 1, 1, vec![255; 32 * 32 * 4])?;
        let (sprite, transform) = project_quad(
            &quad,
            [1., 1., 1., 0.75],
            7,
            &Handle::default(),
            &atlas,
            viewport,
        )
        .ok_or("visible quad")?;
        let mut vertices = Vertices::default();
        vertices.push(
            &lighting,
            &quad,
            0,
            QuadLayer::Overlay,
            (&sprite, transform, viewport),
            Some(viewport.scroll),
        );
        assert_eq!(vertices.positions.len(), 4 * 5);
        assert_eq!(vertices.indices.len(), 3 * 4 * 6);
        assert!(
            vertices
                .colors
                .windows(2)
                .any(|pair| pair[0][0] != pair[1][0])
        );
        for ((position, uv), color) in vertices
            .positions
            .iter()
            .zip(&vertices.uv)
            .zip(&vertices.colors)
        {
            assert_eq!(position[2], 0.007);
            assert!((0.25..=1.).contains(&uv[0]));
            assert!((0. ..=1.).contains(&uv[1]));
            assert_eq!(color[3], 0.375);
            let screen = [position[0] * 2. + 24., 24. - position[1] * 2.];
            let mut expected = lighting.quad_tint_at(&quad, 0, QuadLayer::Overlay, screen);
            expected[3] *= 0.75;
            assert_eq!(*color, expected);
        }
        Ok(())
    }
}

#[cfg(test)]
mod reachability_tests {
    use super::*;
    use crate::play::{PlayView, Pushed, play_channel};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, VisibleAppearance,
        WorldSpatialEntity,
    };

    #[test]
    fn received_creature_light_reaches_interpolated_bevy_mesh_and_clears_on_logout()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
        view.apply_pushed(&Pushed {
            world_clock: Some(oteryn_session::world_clock::WorldClock {
                tibian_minute: 0,
                light_level: 0,
                light_color: 215,
            }),
            appearances: Some(vec![VisibleAppearance {
                entity: WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: EntityKind::Player,
                    entity: EntityRef {
                        identity: [1; 16],
                        generation: 1,
                    },
                    position: ActorPosition {
                        x: 0,
                        y: 0,
                        floor: 7,
                    },
                    detail: EntityDetail::Actor {
                        direction: StepDirection::South,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                },
                look: None,
                light: Some((8, 215)),
                forge_stacks: None,
            }]),
            ..default()
        })?;
        let mut host = HostOwner::new(None)?;
        let (link, _, _) = play_channel();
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
                size: UVec2::new(640, 480),
            })
            .add_systems(Update, project);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        let cache = &app.world().resource::<SceneCache>().smooth;
        assert_eq!(cache.batches.len(), 2);
        let entity = cache.batches[0].0;
        let handle = cache.batches[0].1.clone();
        let mesh = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(&handle)
            .ok_or("world mesh")?;
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            return Err("missing interpolated vertex colors".into());
        };
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return Err("missing world positions".into());
        };
        assert!(
            positions
                .windows(2)
                .zip(colors.windows(2))
                .any(|(p, c)| p[0][2] == p[1][2] && c[0][0] != c[1][0])
        );
        app.update();
        assert_eq!(
            app.world().resource::<SceneCache>().smooth.batches[0].0,
            entity
        );
        app.world_mut().non_send_mut::<HostOwner>().play = None;
        app.update();
        assert_eq!(
            app.world().get::<Visibility>(entity),
            Some(&Visibility::Hidden)
        );
        Ok(())
    }
}

#[cfg(test)]
mod atlas_growth_tests {
    use super::*;
    use crate::play::{PlayView, Pushed, play_channel};
    use bevy::{asset::AssetPlugin, ecs::message::Messages};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
        VisibleAppearance, WorldSpatialEntity,
    };

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// A new name appends glyph cells, so the drawn atlas becomes wider.
    fn push(app: &mut App, name: &str, light: Option<(u8, u8)>) -> TestResult {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        host.play
            .as_mut()
            .ok_or("play")?
            .view
            .apply_pushed(&Pushed {
                world_clock: Some(oteryn_session::world_clock::WorldClock {
                    tibian_minute: 720,
                    light_level: 255,
                    light_color: 215,
                }),
                appearances: Some(vec![VisibleAppearance {
                    entity: WorldSpatialEntity {
                        motion: None,
                        display_name: Some(EntityDisplayName::new(name).map_err(|_| "name")?),
                        kind: EntityKind::Player,
                        entity: EntityRef {
                            identity: [1; 16],
                            generation: 1,
                        },
                        position: ActorPosition {
                            x: 0,
                            y: 0,
                            floor: 7,
                        },
                        detail: EntityDetail::Actor {
                            direction: StepDirection::South,
                            appearance_ref: 1,
                            health_percent: 100,
                        },
                    },
                    look: None,
                    light,
                    forge_stacks: None,
                }]),
                ..default()
            })?;
        Ok(())
    }

    fn fixture() -> TestResult<App> {
        let mut host = HostOwner::new(None)?;
        let (link, _, _) = play_channel();
        host.play = Some(super::super::super::owner::ActivePlay {
            view: PlayView::new(TileCoord::new(0, 0), 7, &[])?,
            link,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<ColorMaterial>()
            .insert_non_send(host)
            .init_resource::<SceneCache>()
            .insert_resource(WorldViewport {
                origin: UVec2::ZERO,
                size: UVec2::new(640, 480),
            })
            .add_systems(Update, project);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        Ok(app)
    }

    /// Runs one frame. Bevy rebuilds a 2D material's texture binding only on this event.
    fn frame_rebuilds_material(app: &mut App) -> bool {
        app.update();
        app.world_mut()
            .resource_mut::<Messages<AssetEvent<ColorMaterial>>>()
            .drain()
            .any(|event| matches!(event, AssetEvent::Modified { .. }))
    }

    fn image_width(app: &App) -> TestResult<u32> {
        let cache = app.world().resource::<SceneCache>();
        let images = app.world().resource::<Assets<Image>>();
        let handle = cache.atlas_image().ok_or("atlas image")?;
        Ok(images.get(handle).ok_or("image")?.width())
    }

    #[test]
    fn a_grown_atlas_rebinds_the_lit_material_on_this_and_the_next_frame() -> TestResult {
        let mut app = fixture()?;
        push(&mut app, "A", Some((8, 215)))?;
        app.update();
        app.update();
        let width = image_width(&app)?;
        push(&mut app, "ABCDEF", Some((8, 215)))?;
        assert!(frame_rebuilds_material(&mut app));
        assert!(image_width(&app)? > width);
        // The atlas can also grow in a frame without light, so every lit frame binds again.
        assert!(frame_rebuilds_material(&mut app));
        Ok(())
    }

    /// Whether a texture coordinate lies on the border of two 32-pixel atlas cells.
    fn on_cell_border(texel: f32) -> bool {
        let cell = texel / 32.;
        (cell - cell.round()).abs() * 32. < 0.005
    }

    #[test]
    fn no_drawn_quad_samples_on_the_border_of_the_next_atlas_cell() -> TestResult {
        let mut app = fixture()?;
        push(&mut app, "A", None)?;
        app.update();
        app.update();
        let mut sprites = app.world_mut().query_filtered::<&Sprite, With<WorldQuad>>();
        let mut rects = 0;
        for rect in sprites.iter(app.world()).filter_map(|sprite| sprite.rect) {
            rects += 1;
            let edges = [rect.min.x, rect.min.y, rect.max.x, rect.max.y];
            assert!(!edges.into_iter().any(on_cell_border), "{rect:?}");
        }
        assert!(rects > 0);

        push(&mut app, "A", Some((8, 215)))?;
        app.update();
        app.update();
        let world = app.world();
        let cache = world.resource::<SceneCache>();
        let handle = cache.atlas_image().ok_or("atlas image")?;
        let image = world.resource::<Assets<Image>>();
        let size = image.get(handle).ok_or("image")?.size_f32();
        let meshes = world.resource::<Assets<Mesh>>();
        let mut vertices = 0;
        for (_, handle) in &cache.smooth.batches {
            let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) = meshes
                .get(handle)
                .and_then(|mesh| mesh.attribute(Mesh::ATTRIBUTE_UV_0))
            else {
                return Err("mesh coordinates".into());
            };
            vertices += uvs.len();
            for [u, v] in uvs {
                assert!(
                    !on_cell_border(u * size.x) && !on_cell_border(v * size.y),
                    "{u} {v}"
                );
            }
        }
        assert!(vertices > 0);
        Ok(())
    }

    #[test]
    fn an_atlas_grown_in_daylight_is_rebound_when_the_light_returns() -> TestResult {
        let mut app = fixture()?;
        push(&mut app, "A", Some((8, 215)))?;
        app.update();
        app.update();
        let width = image_width(&app)?;
        push(&mut app, "ABCDEF", None)?;
        frame_rebuilds_material(&mut app);
        frame_rebuilds_material(&mut app);
        assert!(image_width(&app)? > width);
        push(&mut app, "ABCDEF", Some((8, 215)))?;
        assert!(frame_rebuilds_material(&mut app));
        let cache = &app.world().resource::<SceneCache>();
        let material = cache.smooth.material.as_ref().ok_or("material")?;
        let materials = app.world().resource::<Assets<ColorMaterial>>();
        assert_eq!(
            materials.get(material).and_then(|m| m.texture.as_ref()),
            cache.atlas_image()
        );
        Ok(())
    }
}

#[cfg(test)]
mod preparation_order_tests {
    use super::*;
    use bevy::{
        ecs::schedule::{Schedule, ScheduleLabel, Schedules},
        render::{
            Render, RenderApp, erased_render_asset::prepare_erased_assets,
            render_asset::prepare_assets, texture::GpuImage,
        },
    };
    use std::any::TypeId;

    /// Whether the render schedule prepares images before materials when the two systems are
    /// added in the given order.
    fn image_first(image_added_first: bool) -> Result<bool, Box<dyn std::error::Error>> {
        fn type_of<M>(system: impl IntoSystem<(), (), M>) -> TypeId {
            IntoSystem::into_system(system).system_type()
        }
        let mut render = SubApp::new();
        render.update_schedule = Some(Render.intern());
        render.add_schedule(Schedule::new(Render));
        if image_added_first {
            render.add_systems(Render, prepare_assets::<GpuImage>);
        }
        render.add_systems(
            Render,
            prepare_erased_assets::<MeshMaterial2d<ColorMaterial>>,
        );
        if !image_added_first {
            render.add_systems(Render, prepare_assets::<GpuImage>);
        }
        let mut app = App::new();
        app.insert_sub_app(RenderApp, render);
        install(&mut app);
        let world = app.sub_app_mut(RenderApp).world_mut();
        let mut schedule = world
            .resource_mut::<Schedules>()
            .remove(Render)
            .ok_or("render schedule")?;
        schedule.initialize(world)?;
        let order: Vec<_> = schedule
            .systems()?
            .map(|(_, system)| system.system_type())
            .collect();
        let at = |wanted| order.iter().position(|system| *system == wanted);
        let image = at(type_of(prepare_assets::<GpuImage>)).ok_or("image system")?;
        let material = at(type_of(
            prepare_erased_assets::<MeshMaterial2d<ColorMaterial>>,
        ))
        .ok_or("material system")?;
        Ok(image < material)
    }

    #[test]
    fn a_grown_atlas_image_is_prepared_before_its_material()
    -> Result<(), Box<dyn std::error::Error>> {
        // Bevy picks some order for unrelated systems, so only one of these could hold by chance.
        assert!(image_first(true)?);
        assert!(image_first(false)?);
        Ok(())
    }
}
