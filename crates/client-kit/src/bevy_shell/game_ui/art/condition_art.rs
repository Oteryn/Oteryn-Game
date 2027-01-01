//! Pictures of the condition slots: the cells of the OTClient `player-state-flags` strip and
//! small code-made glyphs for the conditions the strip does not draw. The strip is part of the
//! binary, so a condition has its picture without any installed file; an installed strip or a
//! picture under the slot's own key replaces it once loaded.
use super::ArtSlot;
use crate::bevy_shell::ui::OptionalArt;
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use std::collections::HashMap;

/// The strip, relative to the UI asset root.
const STRIP: &str = "images/game/states/player-state-flags.png";
const STRIP_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../apps/client/installer/ui-assets/images/game/states/player-state-flags.png"
));
/// The side of one strip cell and of one glyph.
const SIDE: u32 = 9;
const CELLS: u8 = 41;

/// The shape of a glyph on a 7x7 grid, its left pixel in bit 6; an outline makes it 9x9.
type Mask = [u8; 7];
const FLASK: Mask = [
    0b0011100, 0b0001000, 0b0011100, 0b0111110, 0b0111110, 0b0111110, 0b0011100,
];
/// The hourglass of a timer without a glyph of its own.
const TIMER: ([u8; 3], Mask) = (
    [222, 190, 120],
    [
        0b1111111, 0b0100010, 0b0011100, 0b0001000, 0b0010100, 0b0111110, 0b1111111,
    ],
);
/// The conditions without a strip cell, by slot key.
const GLYPHS: &[(&str, [u8; 3], Mask)] = &[
    (
        "condition-attributes",
        [240, 196, 72],
        [
            0b0001000, 0b0001000, 0b1111111, 0b0111110, 0b0011100, 0b0110110, 0b1100011,
        ],
    ),
    (
        "condition-battle-instinct",
        [226, 96, 70],
        [
            0b1001001, 0b1001001, 0b1011011, 0b0010010, 0b0110110, 0b0100100, 0b0100100,
        ],
    ),
    (
        "condition-food",
        [214, 132, 70],
        [
            0b0011100, 0b0111110, 0b0111110, 0b0011110, 0b0001101, 0b0000011, 0b0000110,
        ],
    ),
    (
        "condition-invisible",
        [150, 196, 232],
        [
            0b0000011, 0b0111110, 0b1100101, 0b1001001, 0b1010011, 0b0111110, 0b1100000,
        ],
    ),
    (
        "condition-light",
        [250, 222, 92],
        [
            0b0001000, 0b0100010, 0b0011100, 0b1011101, 0b0011100, 0b0100010, 0b0001000,
        ],
    ),
    (
        "condition-muted",
        [222, 222, 222],
        [
            0b0111110, 0b1101011, 0b1110111, 0b1101011, 0b0111110, 0b0011000, 0b0010000,
        ],
    ),
    ("condition-oteryn-item-tibia-i35563", [232, 206, 80], FLASK),
    ("condition-oteryn-item-tibia-i49271", [178, 102, 220], FLASK),
    ("condition-oteryn-item-tibia-i7439", [222, 74, 58], FLASK),
    ("condition-oteryn-item-tibia-i7440", [92, 146, 232], FLASK),
    ("condition-oteryn-item-tibia-i7443", [104, 190, 84], FLASK),
    (
        "condition-outfit",
        [196, 150, 220],
        [
            0b0110110, 0b1111111, 0b1011101, 0b0011100, 0b0011100, 0b0011100, 0b0011100,
        ],
    ),
    (
        "condition-pacified",
        [236, 236, 228],
        [
            0b0011100, 0b0101010, 0b1001001, 0b1001001, 0b1011101, 0b0101010, 0b0011100,
        ],
    ),
    (
        "condition-recovery",
        [236, 88, 88],
        [
            0b0011100, 0b0011100, 0b1111111, 0b1111111, 0b1111111, 0b0011100, 0b0011100,
        ],
    ),
    (
        "condition-regeneration",
        [110, 206, 96],
        [
            0b0110110, 0b1111111, 0b1111111, 0b1111111, 0b0111110, 0b0011100, 0b0001000,
        ],
    ),
    (
        "condition-resting-area",
        [120, 176, 240],
        [
            0b1000000, 0b1000000, 0b1110000, 0b1111111, 0b1111111, 0b1000001, 0b1000001,
        ],
    ),
    (
        "condition-skill-bonus",
        [120, 214, 110],
        [
            0b0001000, 0b0011100, 0b0111110, 0b1111111, 0b0011100, 0b0011100, 0b0011100,
        ],
    ),
    (
        "condition-wealth-duplex",
        [240, 192, 64],
        [
            0b0111000, 0b1000100, 0b1010100, 0b1011110, 0b0110001, 0b0010101, 0b0001110,
        ],
    ),
];

/// The slots that show one of the glyphs.
#[cfg(test)]
pub(super) fn glyph_keys() -> impl Iterator<Item = &'static str> {
    GLYPHS.iter().map(|(key, ..)| *key)
}

/// The strip cell a slot key names.
fn cell(key: &str) -> Option<u8> {
    let cell = key
        .strip_prefix("player-state-flags-")?
        .parse::<u8>()
        .ok()?;
    (cell < CELLS).then_some(cell)
}

/// The place of the slot's picture in the strip.
pub(super) fn strip_cell(key: &str) -> Option<Rect> {
    cell(key).map(cell_rect)
}

pub(super) fn owns(key: &str) -> bool {
    cell(key).is_some() || key.starts_with("condition-")
}

fn cell_rect(cell: u8) -> Rect {
    let side = SIDE as f32;
    let x = f32::from(cell) * side;
    Rect::new(x, 0., x + side, side)
}

fn strip() -> Option<Image> {
    Image::from_buffer(
        STRIP_PNG,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::nearest(),
        RenderAssetUsages::default(),
    )
    .ok()
}

fn glyph(key: &str) -> Image {
    let (color, rows) = GLYPHS
        .iter()
        .find(|(name, ..)| *name == key)
        .map_or(TIMER, |(_, color, rows)| (*color, *rows));
    let filled = |x: u32, y: u32| {
        // The grid starts at pixel 1, the outline takes the border.
        (1..8).contains(&x) && (1..8).contains(&y) && rows[y as usize - 1] & (0x80_u8 >> x) != 0
    };
    let mut pixels = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let [r, g, b] = if filled(x, y) {
                if !filled(x, y - 1) {
                    color.map(|v| v.saturating_add(38))
                } else {
                    color.map(|v| v.saturating_sub((y as u8 - 1) * 6))
                }
            } else if filled(x + 1, y)
                || filled(x, y + 1)
                || (x > 0 && filled(x - 1, y))
                || (y > 0 && filled(x, y - 1))
            {
                color.map(|v| v / 5)
            } else {
                pixels.extend([0; 4]);
                continue;
            };
            pixels.extend([r, g, b, 255]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Shows the built-in picture of a condition slot at once, then the installed one when there is
/// one and it has loaded. The slot is settled (`fallback_only`) when nothing is left to load.
pub(super) fn project(
    slot: &mut ArtSlot,
    node: &mut ImageNode,
    images: &mut Assets<Image>,
    built: &mut HashMap<String, Handle<Image>>,
    assets: Option<&AssetServer>,
    catalog: Option<&OptionalArt>,
) {
    let cell = cell(&slot.key);
    let own = catalog.is_some_and(|c| c.contains(&slot.path()));
    if let Some(handle) = &slot.handle {
        let Some(size) = images.get(handle).map(Image::size) else {
            return;
        };
        if own {
            node.rect = None;
        } else if size != UVec2::new(u32::from(CELLS) * SIDE, SIDE) {
            return;
        }
        node.image = handle.clone();
        slot.fallback_only = true;
        return;
    }
    let shared = cell.map_or(slot.key.as_str(), |_| STRIP);
    let picture = built.entry(shared.to_owned()).or_insert_with(|| {
        let strip = cell.and_then(|_| strip());
        images.add(strip.unwrap_or_else(|| glyph(&slot.key)))
    });
    node.image = picture.clone();
    node.rect = cell.map(cell_rect);
    node.color = Color::WHITE;
    let file = if own {
        Some(slot.path())
    } else {
        (cell.is_some() && catalog.is_some_and(|c| c.contains(STRIP))).then(|| STRIP.to_owned())
    };
    match (file, assets) {
        (Some(file), Some(assets)) => slot.handle = Some(assets.load(file)),
        _ => slot.fallback_only = true,
    }
}
