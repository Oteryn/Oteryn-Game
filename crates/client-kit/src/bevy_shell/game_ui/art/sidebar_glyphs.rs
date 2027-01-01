//! Oteryn sidebar glyphs. Each mask uses a twelve-unit grid with the left pixel in bit 11.
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

fn mask(key: &str) -> Option<[u16; 12]> {
    Some(match key {
        "widget-container" => [
            0x000, 0x0f0, 0x108, 0x3fc, 0x402, 0x7fe, 0x462, 0x7fe, 0x402, 0x402, 0x3fc, 0x000,
        ],
        "widget-skills" => [
            0x000, 0x006, 0x006, 0x006, 0x036, 0x036, 0x036, 0x1b6, 0x1b6, 0x1b6, 0x7fe, 0x000,
        ],
        "widget-battle" | "report-hunt" => [
            0x402, 0x606, 0x30c, 0x198, 0x0f0, 0x060, 0x0f0, 0x198, 0x5aa, 0x204, 0x402, 0x000,
        ],
        "report-xp" => [
            0x000, 0x03e, 0x00e, 0x01e, 0x032, 0x060, 0x4c0, 0x780, 0x300, 0x200, 0x7fe, 0x000,
        ],
        "report-impact" => [
            0x020, 0x060, 0x0c0, 0x1ce, 0x39c, 0x7f8, 0x030, 0x060, 0x0c0, 0x180, 0x100, 0x000,
        ],
        "report-shield" => [
            0x060, 0x198, 0x606, 0x666, 0x666, 0x7fe, 0x264, 0x264, 0x168, 0x090, 0x060, 0x000,
        ],
        "report-party" => [
            0x000, 0x060, 0x666, 0x600, 0x0f0, 0x6f6, 0xef7, 0xef7, 0x060, 0x060, 0x000, 0x000,
        ],
        "report-coins" => [
            0x000, 0x1f0, 0x208, 0x1f0, 0x216, 0x1f9, 0x207, 0x1f9, 0x206, 0x1f8, 0x000, 0x000,
        ],
        "report-potion" => [
            0x0f0, 0x060, 0x060, 0x090, 0x108, 0x204, 0x27c, 0x3fc, 0x3fc, 0x1f8, 0x0f0, 0x000,
        ],
        "report-drop" => [
            0x000, 0x3fc, 0x402, 0x402, 0x7fe, 0x060, 0x79e, 0x666, 0x606, 0x7fe, 0x000, 0x000,
        ],
        "report-boss" => [
            0x402, 0x606, 0x3fc, 0x1f8, 0x3fc, 0x264, 0x264, 0x1f8, 0x0f0, 0x150, 0x000, 0x000,
        ],
        "report-chart" | "report-kills" => [
            0x000, 0x002, 0x006, 0x026, 0x066, 0x066, 0x266, 0x666, 0x666, 0x666, 0x000, 0x000,
        ],

        "slot-head" => [
            0x0f0, 0x1f8, 0x3fc, 0x7fe, 0x7fe, 0xfff, 0x666, 0x666, 0x666, 0x666, 0x624, 0x204,
        ],
        "slot-necklace" => [
            0x402, 0x402, 0x402, 0x204, 0x204, 0x108, 0x090, 0x060, 0x0f0, 0x1f8, 0x0f0, 0x060,
        ],
        "slot-backpack" => [
            0x0f0, 0x108, 0x7fe, 0x7fe, 0x601, 0x7fe, 0x666, 0x606, 0x7fe, 0x7fe, 0x606, 0x3fc,
        ],
        "slot-armor" => [
            0x606, 0xf9f, 0xfff, 0xfff, 0xe67, 0x7fe, 0x3fc, 0x3fc, 0x3fc, 0x204, 0x3fc, 0x1f8,
        ],
        "slot-left-hand" => [
            0x007, 0x00f, 0x01e, 0x03c, 0x078, 0x4f0, 0x3e0, 0x1c0, 0x3e0, 0x670, 0xc08, 0x800,
        ],
        "slot-right-hand" => [
            0x060, 0x1f8, 0x7fe, 0xfff, 0xfff, 0x7fe, 0x7fe, 0x3fc, 0x3fc, 0x1f8, 0x0f0, 0x060,
        ],
        "slot-ring" => [
            0x060, 0x0f0, 0x1f8, 0x3fc, 0x70e, 0x606, 0x606, 0x606, 0x606, 0x70e, 0x3fc, 0x0f0,
        ],
        "slot-legs" => [
            0x3fc, 0x3fc, 0x3fc, 0x3fc, 0x3fc, 0x39c, 0x39c, 0x39c, 0x39c, 0x39c, 0x39c, 0x318,
        ],
        "slot-feet" => [
            0x79e, 0x79e, 0x30c, 0x30c, 0x30c, 0x30c, 0x79e, 0xfff, 0xfff, 0x000, 0xfff, 0x000,
        ],
        "slot-ammo" => [
            0x111, 0x333, 0x777, 0x222, 0x222, 0xfff, 0xfff, 0x7fe, 0x7fe, 0x3fc, 0x3fc, 0x3fc,
        ],
        "inventory-purse" => [
            0x000, 0x396, 0x1fc, 0x0f0, 0x1f8, 0x3fc, 0x7fe, 0x7fe, 0x7fe, 0x3fc, 0x1f8, 0x000,
        ],
        "inventory-minimise" => [
            0x000, 0x000, 0x000, 0x000, 0x000, 0x3fc, 0x3fc, 0x000, 0x000, 0x000, 0x000, 0x000,
        ],
        "inventory-maximise" => [
            0x000, 0x000, 0x060, 0x060, 0x060, 0x3fc, 0x3fc, 0x060, 0x060, 0x060, 0x000, 0x000,
        ],
        "inventory-blessings" | "inventory-blessings-gold" | "inventory-blessings-green" => [
            0x000, 0x060, 0x060, 0x060, 0x3fc, 0x3fc, 0x060, 0x060, 0x060, 0x060, 0x060, 0x000,
        ],
        "status-health" => [
            0x000, 0x30c, 0x79e, 0xfff, 0xfff, 0xfff, 0x7fe, 0x3fc, 0x1f8, 0x0f0, 0x060, 0x000,
        ],
        "status-mana" => [
            0x000, 0x060, 0x060, 0x0f0, 0x1f8, 0x3fc, 0x7fe, 0x7fe, 0x7fe, 0x3fc, 0x1f8, 0x000,
        ],
        "combat-expert" => [
            0x000, 0x1fc, 0x180, 0x180, 0x180, 0x1f8, 0x180, 0x180, 0x180, 0x1fc, 0x000, 0x000,
        ],
        "combat-stand" => [
            0x0f0, 0x1f8, 0x1f8, 0x0f0, 0x060, 0x3fc, 0x666, 0x666, 0x060, 0x0f0, 0x198, 0x30c,
        ],
        "combat-chase" => [
            0x018, 0x03c, 0x018, 0x0e0, 0x1f2, 0x37c, 0x660, 0x0f0, 0x1b8, 0x31c, 0x606, 0x003,
        ],
        "combat-pvp-whitehand" => [
            0x040, 0x150, 0x154, 0x154, 0x154, 0x155, 0x755, 0x3ff, 0x1fe, 0x1fe, 0x0fc, 0x0fc,
        ],
        "combat-pvp-yellowhand" => [
            0x040, 0x150, 0x154, 0x154, 0x154, 0x155, 0x755, 0x3ff, 0x1fe, 0x1fe, 0x0fc, 0x0fc,
        ],
        "combat-pvp-dove" => [
            0x000, 0x810, 0xc30, 0xe70, 0xff0, 0xfff, 0x7fe, 0x3fc, 0x0f8, 0x1f0, 0x380, 0x000,
        ],
        "combat-pvp-redfist" => [
            0x000, 0x154, 0x3fe, 0x3fe, 0x3fe, 0x7fe, 0x73e, 0x7fe, 0x3fc, 0x1f8, 0x1f8, 0x0f0,
        ],
        "combat-secure" => [
            0x0f0, 0x198, 0x30c, 0x30c, 0x7fe, 0x7fe, 0x79e, 0x79e, 0x7be, 0x7be, 0x7fe, 0x3fc,
        ],
        "combat-offensive" => [
            0x007, 0x00f, 0x01e, 0x03c, 0x078, 0x4f0, 0x3e0, 0x1c0, 0x3e0, 0x670, 0xc08, 0x800,
        ],
        "combat-defensive" => [
            0x060, 0x1f8, 0x7fe, 0xf9f, 0xe67, 0x7fe, 0x7fe, 0x3fc, 0x3fc, 0x1f8, 0x0f0, 0x060,
        ],
        "combat-balanced" => [
            0x003, 0x807, 0xc0e, 0x61c, 0x338, 0x1f0, 0x0e0, 0x3f8, 0x71c, 0xc06, 0x802, 0x000,
        ],
        "battle-sort" => [
            0x100, 0x380, 0x7c0, 0x100, 0x11e, 0x100, 0x11e, 0x100, 0x11e, 0x100, 0x100, 0x000,
        ],
        "battle-filter-players" => [
            0x0f0, 0x1f8, 0x1f8, 0x1f8, 0x0f0, 0x060, 0x3fc, 0x7fe, 0xfff, 0xfff, 0xfff, 0x7fe,
        ],
        "battle-filter-knight" => [
            0x0f0, 0x3fc, 0x7fe, 0x7fe, 0xfff, 0x606, 0x666, 0x666, 0x666, 0x3fc, 0x1f8, 0x060,
        ],
        "battle-filter-paladin" => [
            0x080, 0x040, 0x020, 0x010, 0x008, 0x7ff, 0x008, 0x010, 0x020, 0x040, 0x080, 0x000,
        ],
        "battle-filter-druid" => [
            0x003, 0x01f, 0x07f, 0x1fe, 0x3fe, 0x7dc, 0x7bc, 0x778, 0x6f0, 0x580, 0x800, 0x000,
        ],
        "battle-filter-sorcerer" => [
            0x060, 0x060, 0x462, 0x36c, 0x1f8, 0xfff, 0xfff, 0x1f8, 0x36c, 0x462, 0x060, 0x060,
        ],
        "battle-filter-monk" => [
            0x0f0, 0x1f8, 0x3fc, 0x204, 0x204, 0x39c, 0x1f8, 0x060, 0x198, 0x3fc, 0x666, 0x606,
        ],
        "battle-filter-summons" => [
            0x000, 0x060, 0x0f0, 0x198, 0x090, 0x060, 0x402, 0x204, 0x3fc, 0x1f8, 0x0f0, 0x060,
        ],
        "battle-filter-npcs" => [
            0x000, 0x7fe, 0xfff, 0xfff, 0x999, 0xfff, 0xfff, 0x7fe, 0x180, 0x100, 0x200, 0x000,
        ],
        "battle-filter-monsters" => [
            0x801, 0xc03, 0xe07, 0xfff, 0x7fe, 0x59a, 0x79e, 0x7fe, 0x606, 0x39c, 0x108, 0x000,
        ],
        "battle-filter-non-skull" => [
            0x0f0, 0x3fc, 0x7fe, 0x7fe, 0x606, 0x606, 0x7fe, 0x3bc, 0x1f8, 0x150, 0x150, 0x000,
        ],
        "battle-filter-party" => [
            0x000, 0x318, 0x7bc, 0x7bc, 0x318, 0x000, 0x318, 0x7bc, 0xfff, 0xfff, 0xfff, 0x000,
        ],
        "battle-filter-guild" => [
            0x400, 0x7fe, 0x7fe, 0x7de, 0x78c, 0x7de, 0x7fe, 0x400, 0x400, 0x400, 0x400, 0x400,
        ],
        _ => return None,
    })
}

pub(super) fn has(key: &str) -> bool {
    mask(key).is_some()
}

pub(super) fn draw(key: &str, rows: [u16; 12]) -> Image {
    let slot = key.starts_with("slot-");
    let (width, height, scale): (usize, usize, usize) = if slot {
        (32, 32, 2)
    } else if key == "inventory-purse" {
        (34, 12, 1)
    } else if key.starts_with("inventory-")
        || key == "combat-secure"
        || key.starts_with("report-")
        || key.starts_with("widget-")
    {
        (12, 12, 1)
    } else if key.starts_with("status-") {
        (12, 11, 1)
    } else {
        (20, 20, 1)
    };
    let filter = key.starts_with("battle-filter-");
    let base: [u8; 3] = match key {
        "widget-battle" => [205, 196, 159],
        "widget-container" => [206, 145, 75],
        "widget-skills" => [197, 182, 122],
        "report-coins" | "report-drop" => [222, 163, 45],
        "report-xp" | "report-hunt" => [123, 194, 77],
        "report-impact" | "report-boss" => [213, 91, 63],
        "report-shield" | "report-potion" => [105, 154, 216],
        "report-party" => [204, 157, 90],
        "status-health" | "combat-pvp-redfist" => [212, 78, 64],
        "status-mana" => [91, 152, 232],
        "inventory-purse" | "inventory-blessings-gold" | "combat-pvp-yellowhand" => [224, 180, 77],
        "combat-secure" | "inventory-blessings-green" => [121, 193, 111],
        "combat-pvp-whitehand" | "combat-pvp-dove" => [228, 227, 221],
        _ if slot => [49, 49, 47],
        _ if filter => [187, 187, 185],
        _ => [183, 185, 182],
    };
    let mut pixels = vec![0; 4 * width * height];
    let mut put = |x: usize, y: usize, color: [u8; 3]| {
        if x >= width || y >= height {
            return;
        }
        let at = (y * width + x) * 4;
        pixels[at..at + 3].copy_from_slice(&color);
        pixels[at + 3] = 255;
    };
    // Battle buttons already have a dynamic raised/inset edge.
    if !filter && (width == 20 || key.starts_with("inventory-")) {
        for x in 0..width {
            put(x, 0, [110; 3]);
            put(x, height - 1, [31; 3]);
        }
        for y in 0..height {
            put(0, y, [110; 3]);
            put(width - 1, y, [31; 3]);
        }
    }
    for shadow in [true, false] {
        let d = usize::from(shadow);
        for (y, bits) in rows.iter().enumerate() {
            for x in 0..12 {
                let bit = 1u16 << (11 - x);
                if bits & bit == 0 {
                    continue;
                }
                let lit = y == 0 || rows[y - 1] & bit == 0 || bits & (bit << 1) == 0;
                let ink = if filter {
                    match (shadow, lit) {
                        (true, _) => [51, 51, 50],
                        (_, true) => [204, 204, 201],
                        _ => base,
                    }
                } else if shadow {
                    if slot { [104; 3] } else { [24; 3] }
                } else if lit && slot {
                    [32; 3]
                } else if lit {
                    base.map(|v| v.saturating_add(38))
                } else {
                    base.map(|v| v.saturating_sub((y * 3) as u8))
                };
                for dy in 0..scale {
                    for dx in 0..scale {
                        put(
                            (width - 12 * scale) / 2 + x * scale + dx + d,
                            height.saturating_sub(12 * scale) / 2 + y * scale + dy + d,
                            ink,
                        );
                    }
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: width as u32,
            height: height as u32,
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
pub(super) fn build(key: &str) -> Option<Image> {
    mask(key).map(|rows| draw(key, rows))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_badges_are_distinct_and_native_size() -> Result<(), &'static str> {
        let mut unique = std::collections::HashSet::new();
        for badge in [
            "hunt", "xp", "impact", "shield", "party", "coins", "potion", "drop", "boss", "chart",
        ] {
            let key = format!("report-{badge}");
            assert!(unique.insert(mask(&key).ok_or("report shape")?));
            assert_eq!(build(&key).ok_or("report art")?.size(), UVec2::splat(12));
        }
        Ok(())
    }

    #[test]
    fn filter_icons_leave_the_edge_to_the_button_and_keep_a_neutral_palette()
    -> Result<(), &'static str> {
        for key in [
            "battle-filter-monsters",
            "battle-filter-knight",
            "battle-filter-npcs",
        ] {
            let image = build(key).ok_or("filter glyph")?;
            let data = image.data.as_deref().ok_or("filter pixels")?;
            assert_eq!(image.size(), UVec2::splat(20));
            assert_eq!(data[3], 0);
            let visible = data.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] != 0);
            assert!(visible.clone().any(|pixel| pixel[0] > 170));
            for pixel in visible {
                assert!(pixel[0].abs_diff(pixel[2]) <= 4);
                assert!(pixel[0].abs_diff(pixel[1]) <= 4);
            }
        }
        Ok(())
    }

    #[test]
    fn native_empty_slots_are_distinct_and_all_combat_modes_have_art() -> Result<(), &'static str> {
        let mut slots = std::collections::HashSet::new();
        for (key, _) in super::super::SLOTS {
            if key.starts_with("slot-") {
                assert!(slots.insert(mask(key).ok_or("equipment shape")?));
                assert_eq!(build(key).ok_or("equipment")?.size(), UVec2::splat(32));
            } else if key.starts_with("combat-") || key.starts_with("inventory-") {
                assert!(has(key), "{key}");
            }
        }
        assert_eq!(slots.len(), 10);
        assert!(build("control-store").is_none());
        Ok(())
    }
}
