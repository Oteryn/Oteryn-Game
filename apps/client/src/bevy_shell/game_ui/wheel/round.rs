//! The round picture of the 36 slices: which slice lies under a point, and its pixels, drawn here.
//! Angles and the shares of a slice are those of OTClient's `wheel.lua`; its pictures come
//! without a usable licence and are not used. The player's own pictures are in `art`.
pub(super) mod art;
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use oteryn_client_ui::wheel_allocation::{SLOT_CAPACITIES, SLOT_DOMAINS};
use std::{f32::consts::TAU, sync::LazyLock};

/// The side of the square picture.
pub(super) const SIZE: u32 = 522;
const CENTRE: f32 = 261.;
/// The outer radii of the rings, from the middle out: the middles of the lines in the original
/// picture, so that a click meets the slice that is drawn there.
const RINGS: [f32; 5] = [52., 104., 156., 208., 261.];

/// Ring, number clockwise from the right, and how many slices the ring has, by slice.
const PLACES: [(u8, u8, u8); 36] = [
    (4, 2, 4),
    (3, 5, 8),
    (2, 8, 12),
    (2, 9, 12),
    (3, 6, 8),
    (4, 3, 4),
    (3, 4, 8),
    (2, 7, 12),
    (1, 5, 8),
    (1, 6, 8),
    (2, 10, 12),
    (3, 7, 8),
    (2, 6, 12),
    (1, 4, 8),
    (0, 2, 4),
    (0, 3, 4),
    (1, 7, 8),
    (2, 11, 12),
    (2, 5, 12),
    (1, 3, 8),
    (0, 1, 4),
    (0, 0, 4),
    (1, 0, 8),
    (2, 0, 12),
    (3, 3, 8),
    (2, 4, 12),
    (1, 2, 8),
    (1, 1, 8),
    (2, 1, 12),
    (3, 0, 8),
    (4, 1, 4),
    (3, 2, 8),
    (2, 3, 12),
    (2, 2, 12),
    (3, 1, 8),
    (4, 0, 4),
];

fn inner(ring: usize) -> f32 {
    ring.checked_sub(1).map_or(0., |ring| RINGS[ring])
}

/// The slice under a point of the picture, counted from its top left corner.
pub(super) fn slice_at(point: Vec2) -> Option<usize> {
    let from = point - Vec2::splat(CENTRE);
    let far = from.length();
    let ring = RINGS.iter().position(|radius| far <= *radius)?;
    let turn = from.y.atan2(from.x).rem_euclid(TAU) / TAU;
    PLACES.iter().position(|&(place, number, count)| {
        usize::from(place) == ring && ((turn * f32::from(count)) as u8).min(count - 1) == number
    })
}

/// The middle of a slice in the picture.
pub(super) fn slice_centre(index: usize) -> Vec2 {
    let Some(&(ring, number, count)) = PLACES.get(index) else {
        return Vec2::splat(CENTRE);
    };
    let ring = usize::from(ring);
    let angle = (f32::from(number) + 0.5) / f32::from(count) * TAU;
    Vec2::splat(CENTRE) + Vec2::from_angle(angle) * (inner(ring) + RINGS[ring]) / 2.
}

/// What the picture shows of the slices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Look {
    pub points: [u16; 36],
    pub open: [bool; 36],
    /// Slices whose full points open a Gem Vessel; they carry a small gem.
    pub vessels: [bool; 36],
    pub selected: Option<usize>,
    pub hover: Option<usize>,
}
impl Look {
    /// How strong the colour of a slice is at this share of its depth. OTClient tints an open
    /// slice weakly and the filled part of it fully.
    fn tint(&self, index: usize, share: u8) -> f32 {
        let filled = u32::from(self.points[index]) * 255
            > u32::from(share) * u32::from(SLOT_CAPACITIES[index]);
        match (filled, self.open[index]) {
            (true, _) => 0.8,
            (false, true) => 0.3,
            (false, false) => 0.08,
        }
    }
}

/// For each pixel its slice, how far it lies from the slice's inner edge (0 to 255) and whether
/// it belongs to the line between two slices.
static MAP: LazyLock<Vec<Option<(u8, u8, bool)>>> = LazyLock::new(|| {
    (0..SIZE * SIZE)
        .map(|pixel| {
            let point = Vec2::new((pixel % SIZE) as f32, (pixel / SIZE) as f32) + Vec2::splat(0.5);
            let index = slice_at(point)?;
            let ring = usize::from(PLACES[index].0);
            let far = point.distance(Vec2::splat(CENTRE));
            let share = (far - inner(ring)) / (RINGS[ring] - inner(ring));
            let line = [Vec2::X, Vec2::Y]
                .iter()
                .any(|step| slice_at(point + *step * 1.5) != Some(index));
            Some((
                u8::try_from(index).ok()?,
                (share.clamp(0., 1.) * 255.) as u8,
                line,
            ))
        })
        .collect()
});

/// Green, red, purple and blue, in the order of the server's domains.
pub(super) const COLORS: [[u8; 3]; 4] =
    [[74, 156, 74], [178, 62, 56], [138, 84, 178], [58, 118, 178]];

pub(super) fn draw(look: &Look) -> Image {
    let mut pixels = Vec::with_capacity(MAP.len() * 4);
    let marks: Vec<(usize, Vec2)> = (0..36)
        .filter(|index| look.vessels[*index])
        .map(|index| (index, slice_centre(index)))
        .collect();
    for (at, place) in MAP.iter().enumerate() {
        let Some((index, share, line)) = *place else {
            pixels.extend([0; 4]);
            continue;
        };
        let index = usize::from(index);
        let color = COLORS[usize::from(SLOT_DOMAINS[index])];
        let tint = look.tint(index, share);
        let mut rgb = color.map(|part| 24. * (1. - tint) + f32::from(part) * tint);
        if look.hover == Some(index) {
            rgb = rgb.map(|part| part + (255. - part) * 0.3);
        }
        if line {
            rgb = [12.; 3];
        }
        if look.selected == Some(index) && (line || share > 245) {
            rgb = [255.; 3];
        }
        let point = Vec2::new(
            (at as u32 % SIZE) as f32 + 0.5,
            (at as u32 / SIZE) as f32 + 0.5,
        );
        if let Some((slice, middle)) = marks
            .iter()
            .find(|(_, middle)| (point - *middle).abs().element_sum() <= 8.)
        {
            let edge = (point - *middle).abs().element_sum() > 6.;
            let full = look.points[*slice] >= SLOT_CAPACITIES[*slice];
            rgb = match (edge, full) {
                (true, _) => [16.; 3],
                (_, true) => [240., 208., 96.],
                _ => [120.; 3],
            };
        }
        pixels.extend(rgb.map(|part| part as u8));
        pixels.push(255);
    }
    image(pixels)
}

fn image(pixels: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slice_is_found_at_its_middle_and_nothing_beside_the_wheel() {
        for index in 0..36 {
            assert_eq!(slice_at(slice_centre(index)), Some(index), "slice {index}");
        }
        for corner in [
            Vec2::ZERO,
            Vec2::new(521., 0.),
            Vec2::new(0., 521.),
            Vec2::splat(521.),
        ] {
            assert_eq!(slice_at(corner), None);
        }
    }

    /// The capacity names the ring and the domain the quarter, as the server's order has them.
    #[test]
    fn a_slice_lies_in_the_ring_of_its_capacity_and_the_quarter_of_its_colour() {
        for index in 0..36 {
            let ring = usize::from(PLACES[index].0);
            assert_eq!([50, 75, 100, 150, 200][ring], SLOT_CAPACITIES[index]);
            let middle = slice_centre(index);
            let quarter = match (middle.x < CENTRE, middle.y < CENTRE) {
                (true, true) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            };
            assert_eq!(quarter, SLOT_DOMAINS[index], "slice {index}");
        }
    }

    #[test]
    fn the_picture_shows_points_hover_and_the_selection() {
        let bare = Look {
            points: [0; 36],
            open: [true; 36],
            vessels: [false; 36],
            selected: None,
            hover: None,
        };
        let first = draw(&bare).data;
        for changed in [
            Look {
                hover: Some(14),
                ..bare.clone()
            },
            Look {
                selected: Some(14),
                ..bare.clone()
            },
            Look {
                points: std::array::from_fn(|index| u16::from(index == 14) * 25),
                ..bare.clone()
            },
        ] {
            assert_ne!(draw(&changed).data, first);
        }
    }
}
