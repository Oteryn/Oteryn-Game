//! Client presentation of server-owned creature lights. No gameplay timers live here.
use crate::{QUAD_INSTANCE_BYTES, QuadInstance};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuadLayer {
    Terrain,
    Overlay,
}

pub const LIT_INSTANCE_BYTES: usize = QUAD_INSTANCE_BYTES + 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointLight {
    /// Painter floor: larger numbers are deeper in the scene.
    pub floor: i16,
    pub position: [f32; 2],
    pub radius: f32,
    pub color: [u8; 3],
}

/// Frontmost opaque floor per cell. Coordinates are relative to the
/// viewport's unscrolled top left. Two guard cells cover camera movement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LightCover {
    stride: usize,
    floors: Vec<i16>,
}

impl LightCover {
    const BORDER: i64 = 2;

    pub(crate) const fn empty() -> Self {
        Self {
            stride: 0,
            floors: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.stride = 0;
        self.floors.clear();
    }

    pub fn reset(&mut self, view: &crate::TileView) {
        let border = 2 * Self::BORDER as usize;
        self.stride = view.columns() as usize + border;
        let len = self.stride * (view.rows() as usize + border);
        self.floors.clear();
        self.floors.resize(len, i16::MAX);
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        let col = usize::try_from(x.checked_add(Self::BORDER)?).ok()?;
        let row = usize::try_from(y.checked_add(Self::BORDER)?).ok()?;
        if col >= self.stride {
            return None;
        }
        row.checked_mul(self.stride)?.checked_add(col)
    }

    pub fn cover(&mut self, x: i64, y: i64, floor: i16) {
        if let Some(i) = self.index(x, y)
            && let Some(cell) = self.floors.get_mut(i)
        {
            *cell = (*cell).min(floor);
        }
    }

    fn at(&self, p: [f32; 2], tile: Option<f32>) -> i16 {
        if self.floors.is_empty() {
            return i16::MAX;
        }
        let Some(tile) = tile else {
            return i16::MAX;
        };
        let [x, y] = p.map(|v| (v / tile).floor() as i64);
        self.index(x, y)
            .and_then(|i| self.floors.get(i))
            .copied()
            .unwrap_or(i16::MAX)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneLighting {
    /// Per-frame overlay ranges and their opacity percentage; later ranges take precedence.
    pub opacity: Vec<(std::ops::Range<usize>, u8)>,
    pub ambient: [u8; 3],
    pub sources: Vec<PointLight>,
    /// Size of a world tile for lights whose radius is encoded in tiles.
    /// Generic, non-world sprite batches use a normalized radial profile.
    pub world_tile_px: Option<f32>,
    pub cover: LightCover,
    /// Emissive UI palette, in atlas UV coordinates.
    pub palette: Option<[f32; 4]>,
    /// Transient overlays appended after world sprites use their original colors.
    pub emissive_from: Option<usize>,
    /// Dimming of bounded painter-order ranges (lower floors); UI quads lie outside them.
    pub dimmed: Vec<(std::ops::Range<usize>, u8)>,
}

impl Default for SceneLighting {
    fn default() -> Self {
        Self {
            opacity: Vec::new(),
            ambient: [255; 3],
            sources: Vec::new(),
            world_tile_px: None,
            cover: LightCover::empty(),
            palette: None,
            emissive_from: None,
            dimmed: Vec::new(),
        }
    }
}

/// The indexed Tibia colour cube used by both world and creature light.
#[must_use]
pub fn light_color(index: u8) -> [u8; 3] {
    // Outside the 6 x 6 x 6 palette no RGB channel contributes light.
    if index >= 216 {
        return [0; 3];
    }
    let index = u16::from(index);
    [index / 36 % 6, index / 6 % 6, index % 6].map(|v| (v * 51) as u8)
}

impl SceneLighting {
    pub fn set_opacity(
        &mut self,
        range: std::ops::Range<usize>,
        percentage: u8,
    ) -> Result<(), crate::BatchError> {
        if range.start > range.end || range.end > crate::MAX_BATCH_QUADS || percentage > 100 {
            return Err(crate::BatchError::InvalidView);
        }
        if self.opacity.len() == crate::MAX_BATCH_QUADS {
            return Err(crate::BatchError::CapacityExceeded {
                max: crate::MAX_BATCH_QUADS,
            });
        }
        if !range.is_empty() {
            self.opacity.push((range, percentage));
        }
        Ok(())
    }
    // A tile of distance consumes one fifth of peak intensity. Use this same
    // envelope when culling subdivisions or strong lights get cut off early.
    fn strength(&self, radius: f32, distance: f32) -> f32 {
        if let Some(tile) = self.world_tile_px.filter(|v| v.is_finite() && *v > 0.) {
            // Preserve the light map's operation order. Normalizing the pixel
            // distance before subtracting the level affects RGB8 truncation
            // at non-power-of-two zoom levels.
            let level = radius / tile;
            let distance_tiles = distance * tile.recip();
            let strength = (level - distance_tiles) * 0.2;
            if strength < 0.01 {
                0.
            } else {
                strength.min(1.)
            }
        } else {
            (1. - distance / radius).clamp(0., 1.)
        }
    }

    /// Composite overlapping sources by channel, independently of order.
    #[must_use]
    pub fn sample(&self, position: [f32; 2]) -> [f32; 3] {
        self.sample_inner(position, false)
    }

    fn sample_inner(&self, position: [f32; 2], grid: bool) -> [f32; 3] {
        let floor = self.ambient.map(|v| f32::from(v) / 255.0);
        let mut rgb = floor;
        let visible_floor = self.cover.at(position, self.world_tile_px);
        for light in &self.sources {
            if light.floor > visible_floor {
                continue;
            }
            if !light.radius.is_finite() || light.radius <= 0.0 {
                continue;
            }
            // The light map receives integer pixel positions. Quantising just
            // the source avoids losing a whole RGB8 level to subpixel camera drift.
            let origin = if grid {
                light.position.map(f32::round)
            } else {
                light.position
            };
            let dx = position[0] - origin[0];
            let dy = position[1] - origin[1];
            if dx.abs() >= light.radius || dy.abs() >= light.radius {
                continue;
            }
            let distance = dx.hypot(dy);
            let strength = self.strength(light.radius, distance);
            for ((channel, color), base) in rgb.iter_mut().zip(light.color).zip(floor) {
                let peak = f32::from(color) / 255.0;
                let sample = peak * strength;
                if self.world_tile_px.is_some() {
                    *channel = channel.max(sample);
                } else if sample > base {
                    // Smoothstep only inside the original footprint. Always use
                    // the ambient baseline so overlapping lights are order independent.
                    let t = (sample - base) / (peak - base);
                    let eased = base + (peak - base) * t * t * (3.0 - 2.0 * t);
                    *channel = channel.max(eased);
                }
            }
        }
        rgb
    }

    /// GPU upload extends the stable quad layout with linear RGB and overlay opacity.
    /// The shader samples an sRGB texture in linear space, so convert light here.
    #[must_use]
    pub fn instance_bytes(&self, instances: &[QuadInstance]) -> Vec<u8> {
        self.upload_bytes(instances, true)
    }

    /// Terrain uses the same light samples without sprite overlay opacity ranges.
    #[must_use]
    pub fn opaque_instance_bytes(&self, instances: &[QuadInstance]) -> Vec<u8> {
        self.upload_bytes(instances, false)
    }

    /// The native GPU and alternative hosts share the exact per-quad linear tint.
    /// Terrain ignores overlay opacity; all other painter-order rules are identical.
    #[must_use]
    pub fn quad_tint(&self, quad: &QuadInstance, index: usize, layer: QuadLayer) -> [f32; 4] {
        self.quad_tint_at(
            quad,
            index,
            layer,
            [
                quad.position[0] + quad.size[0] / 2.,
                quad.position[1] + quad.size[1] / 2.,
            ],
        )
    }

    /// Continuous screen-space light for interpolated vertices, retaining the original
    /// quad's emissivity, floor dimming and painter-order opacity rules.
    #[must_use]
    pub fn quad_tint_at(
        &self,
        quad: &QuadInstance,
        index: usize,
        layer: QuadLayer,
        position: [f32; 2],
    ) -> [f32; 4] {
        self.prepare_quad(quad, index, layer).tint_at(position)
    }

    /// Resolve painter-order ranges once for all samples of an interpolated quad.
    #[must_use]
    pub fn prepare_quad(
        &self,
        quad: &QuadInstance,
        index: usize,
        layer: QuadLayer,
    ) -> QuadLighting<'_> {
        let emissive = self.emissive_from.is_some_and(|start| index >= start)
            || self.palette.is_some_and(|p| {
                quad.uv[0] >= p[0] && quad.uv[1] >= p[1] && quad.uv[2] <= p[2] && quad.uv[3] <= p[3]
            });
        let brightness = self
            .dimmed
            .iter()
            .find(|(r, _)| r.contains(&index))
            .map_or(1.0, |(_, d)| 1.0 - f32::from((*d).min(100)) / 100.0);
        let alpha = if layer == QuadLayer::Terrain {
            1.
        } else {
            self.opacity
                .iter()
                .rev()
                .find(|(range, _)| range.contains(&index))
                .map_or(1.0, |(_, p)| f32::from((*p).min(100)) / 100.0)
        };
        QuadLighting {
            scene: self,
            emissive,
            brightness,
            alpha,
        }
    }

    fn upload_bytes(&self, instances: &[QuadInstance], overlays: bool) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(instances.len() * LIT_INSTANCE_BYTES);
        for (index, quad) in instances.iter().enumerate() {
            bytes.extend_from_slice(&quad.to_bytes());
            let layer = if overlays {
                QuadLayer::Overlay
            } else {
                QuadLayer::Terrain
            };
            for value in self.quad_tint(quad, index, layer) {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
        bytes
    }
}

/// Fixed-size cache of raw, unmodified light texels shared by world sprites.
/// Clear on SceneLighting changes. Camera movement alone does not move the grid.
#[derive(Default)]
pub struct LightGridCache {
    slots: Vec<([i32; 2], [f32; 3])>,
}
impl LightGridCache {
    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

impl SceneLighting {
    fn grid_tile(&self) -> Option<f32> {
        self.world_tile_px.filter(|v| v.is_finite() && *v >= 1.)
    }

    fn filtered_rgb(&self, p: [f32; 2], mut cache: Option<&mut LightGridCache>) -> [f32; 3] {
        let Some(tile) = self.grid_tile() else {
            return self.sample(p);
        };
        if self.sources.is_empty() {
            return self.ambient.map(|c| f32::from(c) / 255.);
        }
        let uv = p.map(|x| x / tile - 0.5);
        // Keep a full tile of headroom for the neighbouring sample.
        if !uv.iter().all(|v| v.is_finite() && v.abs() < 8_388_608.) {
            return self.sample(p);
        }
        let [x, y] = uv.map(|v| v.floor() as i32);
        let [fx, fy] = uv.map(|v| v - v.floor());
        // Apply occlusion separately at each tile centre. RGB8 filtering precedes
        // per-sprite brightness, sRGB conversion, and painter-order alpha.
        let mut texel = |x: i32, y: i32| {
            let read = || {
                let center = [x, y].map(|i| (i as f32 + 0.5) * tile);
                self.sample_inner(center, true).map(|c| (c * 255.).floor())
            };
            let Some(grid) = cache.as_deref_mut() else {
                return read();
            };
            if grid.slots.is_empty() {
                grid.slots.resize(64 * 64, ([i32::MIN; 2], [0.; 3]));
            }
            let slot = &mut grid.slots[((y & 63) * 64 + (x & 63)) as usize];
            if slot.0 != [x, y] {
                *slot = ([x, y], read());
            }
            slot.1
        };
        let a = texel(x, y);
        let b = texel(x + 1, y);
        let c = texel(x, y + 1);
        let d = texel(x + 1, y + 1);
        std::array::from_fn(|i| {
            let top = a[i] + fx * (b[i] - a[i]);
            let bottom = c[i] + fx * (d[i] - c[i]);
            (top + fy * (bottom - top)) / 255.
        })
    }
}

/// Per-quad lighting parameters shared by all vertices of the same sprite.
pub struct QuadLighting<'a> {
    scene: &'a SceneLighting,
    emissive: bool,
    brightness: f32,
    alpha: f32,
}

impl QuadLighting<'_> {
    /// Only subdivide a quad when a source can exceed ambient light.
    /// The closest point bounds the radial contribution everywhere on it.
    #[must_use]
    pub fn varies_in(&self, min: [f32; 2], max: [f32; 2]) -> bool {
        // Include both neighbouring light texels even outside the geometric radius.
        let (min, max) = if let Some(tile) = self.scene.grid_tile() {
            (
                min.map(|v| ((v / tile - 0.5).floor() + 0.5) * tile),
                max.map(|v| ((v / tile - 0.5).ceil() + 0.5) * tile),
            )
        } else {
            (min, max)
        };
        !self.emissive
            && self.brightness > 0.
            && self.scene.ambient != [255; 3]
            && self.scene.sources.iter().any(|light| {
                let [x, y] = if self.scene.grid_tile().is_some() {
                    light.position.map(f32::round)
                } else {
                    light.position
                };
                let r = light.radius;
                if !r.is_finite() || r <= 0. {
                    return false;
                }
                let dx = (min[0] - x).max(x - max[0]).max(0.);
                let dy = (min[1] - y).max(y - max[1]).max(0.);
                if dx >= r || dy >= r {
                    return false;
                }
                let strength = self.scene.strength(r, dx.hypot(dy)) + 4. * f32::EPSILON;
                light
                    .color
                    .iter()
                    .zip(self.scene.ambient)
                    .any(|(&c, ambient)| {
                        c > ambient && f32::from(c) * strength > f32::from(ambient)
                    })
            })
    }

    #[must_use]
    pub fn vertex_parameters(&self) -> [f32; 2] {
        [self.brightness, self.alpha]
    }

    #[must_use]
    pub fn tint_at(&self, position: [f32; 2]) -> [f32; 4] {
        self.tint_with_grid(position, None)
    }

    #[must_use]
    pub fn tint_with_grid(
        &self,
        position: [f32; 2],
        cache: Option<&mut LightGridCache>,
    ) -> [f32; 4] {
        let rgb = if self.emissive || self.scene.ambient == [255; 3] {
            [1.; 3]
        } else {
            self.scene.filtered_rgb(position, cache)
        };
        let brightness = self.brightness;
        let linear = |value: f32| {
            let value = value * brightness;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let r = linear(rgb[0]);
        let g = if rgb[1] == rgb[0] { r } else { linear(rgb[1]) };
        let b = if rgb[2] == rgb[1] {
            g
        } else if rgb[2] == rgb[0] {
            r
        } else {
            linear(rgb[2])
        };
        [r, g, b, self.alpha]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tile_light_normalizes_distance_before_rgb8_truncation() {
        for tile in [24., 48., 96., 108.] {
            let center = tile * 0.5;
            let scene = SceneLighting {
                ambient: [0; 3],
                world_tile_px: Some(tile),
                sources: vec![PointLight {
                    floor: 7,
                    position: [center - tile / 3., center],
                    radius: tile,
                    color: [255; 3],
                }],
                ..Default::default()
            };
            // A level-one source one third of a tile away gives 33.999996
            // before the 8-bit conversion; subtracting in pixels gave 34.
            assert_eq!(scene.filtered_rgb([center; 2], None), [33. / 255.; 3]);
        }
    }

    #[test]
    fn world_light_filters_rgb8_after_floor_cover() -> Result<(), crate::BatchError> {
        let view = crate::TileView::new(crate::TileCoord::new(0, 0), 32, 3, 2)?;
        let mut s = SceneLighting {
            ambient: [0; 3],
            world_tile_px: Some(32.),
            sources: vec![PointLight {
                floor: 7,
                position: [16.; 2],
                radius: 64.,
                color: [255; 3],
            }],
            ..Default::default()
        };
        assert_eq!(s.filtered_rgb([16.; 2], None), [0.4; 3]);
        s.sources[0].position = [16.01, 15.99];
        assert_eq!(s.filtered_rgb([16.; 2], None), [0.4; 3]);
        s.sources[0].position = [16.; 2];
        assert_eq!(s.filtered_rgb([32.; 2], None), [233. / 1020.; 3]);
        assert_eq!(s.filtered_rgb([0., 16.], None), [0.3; 3]);
        s.cover.reset(&view);
        s.cover.cover(0, 0, 6);
        assert_eq!(s.filtered_rgb([16.; 2], None), [0.; 3]);
        assert_eq!(s.filtered_rgb([32., 16.], None), [0.1; 3]);
        for tile in [None, Some(0.), Some(f32::NAN)] {
            s.world_tile_px = tile;
            assert_eq!(s.filtered_rgb([32.; 2], None), s.sample([32.; 2]));
        }
        Ok(())
    }

    #[test]
    fn tile_filter_reaches_past_geometric_radius() {
        let scene = SceneLighting {
            ambient: [0; 3],
            world_tile_px: Some(32.),
            sources: vec![PointLight {
                floor: 0,
                position: [16.; 2],
                radius: 16.,
                color: [255; 3],
            }],
            ..Default::default()
        };
        let q = QuadLighting {
            scene: &scene,
            emissive: false,
            brightness: 1.,
            alpha: 1.,
        };
        assert!(q.varies_in([33., 16.], [40., 32.]));
        assert!(q.tint_at([33., 16.])[0] > 0.);
        assert!(!q.varies_in([48., 16.], [64., 32.]));
    }

    #[test]
    fn light_palette_does_not_wrap_reserved_indices() {
        assert_eq!(light_color(0), [0; 3]);
        assert_eq!(light_color(1), [0, 0, 51]);
        assert_eq!(light_color(180), [255, 0, 0]);
        assert_eq!(light_color(215), [255; 3]);
        for index in 216..=u8::MAX {
            assert_eq!(light_color(index), [0; 3], "light index {index}");
        }
    }

    #[test]
    fn overlay_alpha_upload_preserves_terrain_opacity() -> Result<(), crate::BatchError> {
        let mut lighting = SceneLighting::default();
        lighting.set_opacity(0..1, 25)?;
        let quad = QuadInstance {
            position: [0.0; 2],
            size: [1.0; 2],
            uv: [0.0; 4],
        };
        let sprites = lighting.instance_bytes(&[quad, quad]);
        let terrain = lighting.opaque_instance_bytes(&[quad, quad]);
        assert_eq!(
            &sprites[LIT_INSTANCE_BYTES - 4..LIT_INSTANCE_BYTES],
            &0.25_f32.to_ne_bytes()
        );
        assert_eq!(
            &sprites[2 * LIT_INSTANCE_BYTES - 4..],
            &1.0_f32.to_ne_bytes()
        );
        for instance in terrain.as_chunks::<LIT_INSTANCE_BYTES>().0 {
            assert_eq!(&instance[LIT_INSTANCE_BYTES - 4..], &1.0_f32.to_ne_bytes());
        }
        assert!(
            lighting
                .set_opacity(std::ops::Range { start: 2, end: 1 }, 50)
                .is_err()
        );
        assert!(lighting.set_opacity(0..1, 101).is_err());
        Ok(())
    }
    #[test]
    fn clxa_local_light_falls_off_and_leaves_ui_emissive() {
        let lighting = SceneLighting {
            opacity: Vec::new(),
            world_tile_px: None,
            cover: LightCover::empty(),
            ambient: [0; 3],
            sources: vec![PointLight {
                floor: 0,
                position: [16.0; 2],
                radius: 64.0,
                color: light_color(180),
            }],
            palette: Some([0.5, 0.5, 1.0, 1.0]),
            emissive_from: None,
            dimmed: Vec::new(),
        };
        assert_eq!(lighting.sample([16.0; 2]), [1.0, 0.0, 0.0]);
        assert_eq!(lighting.sample([48.0, 16.0]), [0.5, 0.0, 0.0]);
        assert_eq!(lighting.sample([80.0, 16.0]), [0.0; 3]);
        let quad = QuadInstance {
            position: [0.0; 2],
            size: [32.0; 2],
            uv: [0.0, 0.0, 0.25, 0.25],
        };
        let bytes = lighting.instance_bytes(&[
            quad,
            QuadInstance {
                uv: [0.6, 0.6, 0.7, 0.7],
                ..quad
            },
        ]);
        assert_eq!(bytes.len(), 2 * LIT_INSTANCE_BYTES);
        assert_eq!(&bytes[..QUAD_INSTANCE_BYTES], &quad.to_bytes());
        for (i, value) in [1.0_f32, 0.0, 0.0].into_iter().enumerate() {
            assert_eq!(
                &bytes[QUAD_INSTANCE_BYTES + i * 4..QUAD_INSTANCE_BYTES + (i + 1) * 4],
                &value.to_ne_bytes()
            );
        }
        for chunk in bytes[LIT_INSTANCE_BYTES + QUAD_INSTANCE_BYTES..]
            .as_chunks::<4>()
            .0
        {
            assert_eq!(chunk, &1.0_f32.to_ne_bytes());
        }
    }
}

#[cfg(test)]
mod effect_tests {
    use super::*;
    #[test]
    fn t012_effect_sprites_remain_visible_in_complete_darkness() {
        let lighting = SceneLighting {
            ambient: [0; 3],
            emissive_from: Some(1),
            ..SceneLighting::default()
        };
        let quad = QuadInstance {
            position: [0.0; 2],
            size: [32.0; 2],
            uv: [0.0, 0.0, 1.0, 1.0],
        };
        let bytes = lighting.instance_bytes(&[quad, quad]);
        for index in 0..2 {
            for channel in 0..3 {
                let at = index * LIT_INSTANCE_BYTES + QUAD_INSTANCE_BYTES + channel * 4;
                assert_eq!(&bytes[at..at + 4], &(index as f32).to_ne_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tint_tests {
    use super::*;
    #[test]
    fn typed_tint_and_gpu_preserve_order_opacity_emission_dimming_and_linear_light() {
        let quad = QuadInstance {
            position: [0.; 2],
            size: [32.; 2],
            uv: [0., 0., 0.25, 0.25],
        };
        let palette = QuadInstance {
            uv: [0.6, 0.6, 0.7, 0.7],
            ..quad
        };
        let lighting = SceneLighting {
            ambient: [128; 3],
            palette: Some([0.5, 0.5, 1., 1.]),
            emissive_from: Some(3),
            dimmed: vec![(0..1, 50), (0..2, 75)],
            opacity: vec![(0..4, 50), (1..3, 25)],
            ..SceneLighting::default()
        };
        let instances = [quad, quad, palette, quad];
        let linear = |value: f32| ((value + 0.055) / 1.055).powf(2.4);
        let expected = [
            [linear(128. / 255. * 0.5); 3],
            [linear(128. / 255. * 0.25); 3],
            [1.; 3],
            [1.; 3],
        ];
        for layer in [QuadLayer::Terrain, QuadLayer::Overlay] {
            let bytes = if layer == QuadLayer::Terrain {
                lighting.opaque_instance_bytes(&instances)
            } else {
                lighting.instance_bytes(&instances)
            };
            for (index, quad) in instances.iter().enumerate() {
                let tint = lighting.quad_tint(quad, index, layer);
                assert_eq!(lighting.quad_tint_at(quad, index, layer, [0.; 2]), tint);
                let alpha = if layer == QuadLayer::Terrain {
                    1.
                } else {
                    [0.5, 0.25, 0.25, 0.5][index]
                };
                assert_eq!(
                    tint,
                    [
                        expected[index][0],
                        expected[index][1],
                        expected[index][2],
                        alpha
                    ]
                );
                let offset = index * LIT_INSTANCE_BYTES + QUAD_INSTANCE_BYTES;
                for (channel, value) in tint.into_iter().enumerate() {
                    assert_eq!(
                        &bytes[offset + channel * 4..offset + (channel + 1) * 4],
                        &value.to_ne_bytes()
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod smooth_tests {
    use super::*;

    #[test]
    fn cover_rejects_deeper_sources_only_on_covered_tiles() -> Result<(), crate::BatchError> {
        let view = crate::TileView::new(crate::TileCoord::new(0, 0), 32, 3, 2)?;
        let mut scene = SceneLighting {
            ambient: [0; 3],
            world_tile_px: Some(32.),
            sources: vec![
                PointLight {
                    floor: 7,
                    position: [16., 16.],
                    radius: 160.,
                    color: [255, 0, 0],
                },
                PointLight {
                    floor: 6,
                    position: [16., 16.],
                    radius: 160.,
                    color: [0, 255, 0],
                },
            ],
            ..Default::default()
        };
        scene.cover.reset(&view);
        scene.cover.cover(0, 0, 6);
        scene.cover.cover(0, 0, 7);
        scene.cover.cover(-1, 0, 5);
        assert_eq!(scene.sample([16., 16.]), [0., 1., 0.]);
        assert_eq!(scene.sample([48., 16.]), [0.8, 0.8, 0.]);
        assert_eq!(scene.sample([-16., 16.]), [0.; 3]);
        scene.sources.reverse();
        assert_eq!(scene.sample([16., 16.]), [0., 1., 0.]);
        scene.cover.clear();
        assert_eq!(scene.sample([16., 16.]), [1., 1., 0.]);
        Ok(())
    }

    #[test]
    fn tile_lights_use_level_minus_distance_at_every_zoom() {
        for tile in [16., 32., 64.] {
            let mut scene = SceneLighting {
                ambient: [0, 51, 0],
                world_tile_px: Some(tile),
                sources: vec![PointLight {
                    floor: 0,
                    position: [0.; 2],
                    radius: 2. * tile,
                    color: [255; 3],
                }],
                ..Default::default()
            };
            assert_eq!(scene.sample([0.; 2]), [0.4; 3]);
            assert_eq!(scene.sample([tile, 0.]), [0.2; 3]);
            assert_eq!(scene.sample([1.98 * tile, 0.]), [0., 0.2, 0.]);
            scene.sources[0].radius = 8. * tile;
            assert_eq!(scene.sample([3. * tile, 0.]), [1.; 3]);
            assert_eq!(scene.sample([6. * tile, 0.]), [0.4; 3]);
            assert_eq!(scene.sample([8. * tile, 0.]), [0., 0.2, 0.]);
        }
    }

    #[test]
    fn local_light_blends_at_ambient_cutoff_and_preserves_overlap_order() {
        let mut scene = SceneLighting {
            ambient: [102; 3],
            sources: vec![
                PointLight {
                    floor: 0,
                    position: [0.; 2],
                    radius: 100.,
                    color: [255, 0, 0],
                },
                PointLight {
                    floor: 0,
                    position: [10., 0.],
                    radius: 80.,
                    color: [170, 255, 0],
                },
            ],
            ..Default::default()
        };
        let overlap = scene.sample([26., 0.]);
        scene.sources.reverse();
        assert_eq!(scene.sample([26., 0.]), overlap);
        let edge = scene.sample([60., 0.]);
        assert_eq!(edge, [0.4; 3]);
        assert!((scene.sample([59., 0.])[0] - edge[0]).abs() < 0.001);
        assert_eq!(scene.sample([0., 0.])[0], 1.);
    }

    #[test]
    fn world_sprite_samples_vary_continuously_across_tile_and_sprite_boundaries() {
        let lighting = SceneLighting {
            ambient: [0; 3],
            sources: vec![PointLight {
                floor: 0,
                position: [0., 16.],
                radius: 64.,
                color: [255; 3],
            }],
            ..SceneLighting::default()
        };
        let quad = QuadInstance {
            position: [0.; 2],
            size: [32.; 2],
            uv: [0., 0., 0.25, 0.25],
        };
        let left = lighting.quad_tint_at(&quad, 0, QuadLayer::Terrain, [0., 16.]);
        let edge = lighting.quad_tint_at(&quad, 0, QuadLayer::Terrain, [32., 16.]);
        let near = lighting.quad_tint_at(&quad, 0, QuadLayer::Terrain, [31.99, 16.]);
        assert_eq!(left, [1.; 4]);
        assert!(left[0] > edge[0]);
        assert!((edge[0] - near[0]).abs() < 0.001);
        let adjacent = QuadInstance {
            position: [32., 0.],
            ..quad
        };
        assert_eq!(
            edge,
            lighting.quad_tint_at(&adjacent, 1, QuadLayer::Terrain, [32., 16.])
        );
    }
}
