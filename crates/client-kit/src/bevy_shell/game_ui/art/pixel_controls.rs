//! Original small relief glyphs for controls absent from the optional art pack.
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

pub(super) fn symbol(key: &str) -> Option<[u8; 7]> {
    Some(match key {
        "control-achievements" => [28, 34, 42, 34, 28, 54, 34],
        "control-animus-mastery" => [8, 28, 62, 42, 62, 20, 20],
        "control-arenas" => [65, 34, 20, 8, 54, 99, 0],
        "control-battle-instinct" => [8, 42, 28, 119, 28, 42, 8],
        "control-boss-cooldowns" => [65, 127, 85, 93, 73, 34, 28],
        "control-boss-rewards" => [85, 127, 0, 127, 73, 73, 127],
        "control-cast-chat" => [127, 65, 85, 65, 127, 16, 32],
        "control-cast-settings" => [120, 75, 79, 75, 120, 0, 62],
        "control-character-effects" => [16, 56, 18, 7, 34, 112, 32],
        "control-character-information" => [24, 24, 61, 88, 89, 25, 37],
        "control-conditions" => [8, 20, 34, 73, 93, 42, 28],
        "control-daily-boost" => [8, 28, 62, 119, 20, 20, 28],
        "control-exiva-lists" | "chat-exiva" => [28, 34, 73, 85, 73, 34, 28],
        "control-guild" => [127, 73, 73, 127, 73, 42, 28],
        "control-guild-bank" => [8, 62, 127, 42, 42, 42, 127],
        "control-guild-wars" => [99, 119, 54, 8, 54, 119, 65],
        "control-guildhall" => [85, 127, 34, 42, 42, 42, 127],
        "control-hireling" => [28, 28, 8, 62, 93, 20, 54],
        "control-house-move-out" => [8, 28, 34, 73, 71, 73, 120],
        "control-house-transfer" => [16, 56, 124, 42, 63, 42, 56],
        "control-house-podium" => [28, 28, 8, 28, 127, 62, 127],
        "control-item-hotkeys" => [127, 85, 127, 93, 127, 0, 0],
        "control-party-effects" => [34, 119, 34, 8, 28, 42, 8],
        "control-potion-durations" => [28, 8, 8, 20, 34, 62, 28],
        "control-raid-schedule" => [65, 127, 85, 127, 93, 73, 127],
        "control-rest-status" => [120, 8, 19, 33, 122, 3, 0],
        "control-toggle-top-menu" => [127, 85, 127, 0, 8, 28, 62],
        "control-world-events" => [56, 116, 102, 78, 85, 34, 28],
        "control-bestiary" => [54, 73, 93, 107, 93, 73, 54],
        "control-change-channel" => [4, 126, 4, 0, 16, 63, 16],
        "control-chat" => [62, 65, 85, 65, 62, 16, 32],
        "control-cyclopedia-map" => [54, 73, 75, 93, 105, 73, 54],
        "control-depot" => [8, 28, 62, 127, 65, 93, 93],
        "control-houses" => [8, 28, 42, 73, 119, 85, 119],
        "control-imbuing" => [8, 20, 54, 99, 65, 34, 28],
        "control-inspection" => [60, 66, 90, 66, 62, 3, 1],
        "control-inventory" => [28, 34, 127, 65, 93, 85, 127],
        "control-loot-containers" => [8, 42, 28, 8, 119, 85, 119],
        "control-map-overview" => [17, 107, 77, 89, 73, 107, 68],
        "control-market" => [62, 85, 127, 85, 65, 93, 127],
        "control-minimap" => [28, 35, 69, 89, 81, 98, 28],
        "control-npc-trade" => [34, 119, 34, 0, 4, 127, 16],
        "control-outfit" => [99, 85, 73, 99, 34, 34, 62],
        "control-outfit-memorial" => [127, 73, 93, 73, 99, 127, 8],
        "control-premium" => [8, 73, 107, 93, 127, 0, 62],
        "control-private-channels" => [60, 66, 90, 90, 127, 23, 55],
        "control-report-bug" => [34, 28, 42, 127, 42, 127, 28],
        "control-report-player" => [36, 118, 39, 4, 116, 84, 84],
        "control-rule-violation-record" => [127, 65, 73, 73, 65, 73, 127],
        "control-stash" => [62, 99, 65, 127, 73, 65, 127],
        "control-store-inbox" => [0, 127, 99, 85, 73, 65, 127],
        "control-welcome-back" => [8, 24, 63, 25, 9, 1, 62],
        "control-zoom-in" | "minimap-zoom-in" => [28, 42, 127, 42, 30, 3, 1],
        "control-zoom-out" | "minimap-zoom-out" => [28, 34, 127, 34, 30, 3, 1],
        "minimap-full-map" => [99, 65, 8, 28, 8, 65, 99],
        "minimap-rose" => [8, 73, 28, 119, 28, 73, 8],
        "widget-close" => [65, 34, 20, 8, 20, 34, 65],
        "widget-maximise" => [0, 8, 8, 62, 8, 8, 0],
        "widget-minimise" => [0, 0, 0, 62, 0, 0, 0],
        "sidebar-add" => [8, 4, 2, 127, 2, 4, 8],
        "sidebar-remove" => [8, 16, 32, 127, 32, 16, 8],
        "control-skills" => [127, 65, 125, 65, 119, 65, 127],
        "control-battle" => [65, 99, 54, 8, 42, 20, 34],
        "control-vip" => [8, 28, 8, 0, 62, 107, 107],
        "control-quest-log" => [62, 69, 92, 68, 92, 70, 62],
        "control-cyclopedia" => [62, 65, 93, 85, 93, 65, 62],
        "control-highscores" => [62, 127, 107, 54, 8, 8, 62],
        "control-manage-shortcuts" => [0, 127, 85, 107, 65, 127, 0],
        "control-party" => [8, 8, 62, 62, 62, 8, 8],
        "control-unjustified-points" => [62, 65, 107, 65, 62, 42, 42],
        "control-kill-tracker" => [28, 34, 73, 93, 73, 34, 28],
        "control-daily-rewards" => [34, 20, 127, 73, 127, 42, 62],
        "control-bosstiary" => [65, 99, 127, 85, 62, 42, 20],
        "control-boss-slots" => [119, 85, 119, 0, 119, 85, 119],
        "control-forge" => [60, 28, 42, 8, 127, 54, 62],
        "control-social" => [8, 42, 93, 8, 62, 119, 85],
        "control-options" => [42, 127, 99, 107, 99, 127, 42],
        "control-logout" => [60, 36, 34, 47, 34, 36, 60],
        "control-spellbook" | "control-spell-list" | "control-spells" => {
            [4, 38, 20, 127, 20, 42, 64]
        }
        "control-imbuements" => [8, 20, 42, 85, 42, 20, 8],
        "control-analysers" | "control-analytics-selector" => [1, 3, 11, 27, 91, 91, 127],
        "control-quest-tracker" => [62, 34, 42, 46, 36, 40, 48],
        "control-compendium" => [54, 73, 127, 73, 119, 73, 54],
        "control-manage" => [0, 119, 0, 119, 0, 119, 0],
        "battle-fold" => [0, 0, 127, 62, 28, 8, 0],
        "battle-filter-players" => [8, 28, 8, 62, 8, 20, 34],
        "battle-filter-knight" => [62, 99, 127, 8, 107, 107, 54],
        "battle-filter-paladin" => [24, 20, 18, 127, 18, 20, 24],
        "battle-filter-druid" => [3, 15, 31, 59, 52, 40, 64],
        "battle-filter-sorcerer" => [8, 42, 28, 127, 28, 42, 8],
        "battle-filter-monk" => [28, 62, 42, 34, 20, 54, 107],
        "battle-filter-summons" => [8, 28, 8, 34, 119, 34, 119],
        "battle-filter-npcs" => [127, 65, 93, 65, 127, 16, 32],
        "battle-filter-monsters" => [65, 119, 62, 42, 62, 20, 34],
        "battle-filter-non-skull" => [29, 34, 73, 85, 34, 84, 40],
        "battle-filter-party" => [34, 119, 34, 85, 34, 119, 85],
        "battle-filter-guild" => [126, 67, 93, 73, 126, 64, 64],
        "control-action-bars" => [0, 127, 85, 127, 85, 127, 0],
        "control-wheel" => [28, 42, 73, 127, 73, 42, 28],
        "control-task-board" => [28, 127, 65, 93, 65, 93, 127],
        "control-task-tracker" => [127, 65, 77, 65, 125, 65, 127],
        "control-prey" => [8, 42, 73, 0, 28, 62, 54],
        "control-prey-widget" => [8, 28, 42, 119, 42, 28, 8],
        "control-bestiary-tracker" => [0, 54, 127, 73, 127, 42, 0],
        "control-bosstiary-tracker" => [65, 99, 62, 85, 62, 42, 28],
        "control-imbuement-tracker" => [8, 20, 34, 73, 34, 20, 8],
        "control-weapon-proficiency" => [3, 7, 14, 92, 56, 56, 68],
        "control-friends" => [34, 119, 34, 0, 54, 127, 119],
        "control-lens-help" => [28, 34, 4, 8, 8, 0, 8],
        "control-player-guide" => [0, 54, 73, 73, 73, 127, 8],
        "combat-offensive" => [1, 3, 6, 44, 24, 20, 32],
        "combat-balanced" => [8, 127, 42, 42, 107, 8, 62],
        "combat-defensive" => [62, 127, 73, 73, 42, 28, 8],
        "combat-secure" => [28, 34, 34, 127, 119, 119, 62],
        "chat-ignore-list" => [28, 34, 69, 73, 81, 34, 28],
        "chat-server-messages" => [127, 65, 93, 65, 127, 16, 32],
        "chat-split" => [127, 73, 73, 73, 73, 73, 127],
        "widget-float" | "chat-float" | "minimap-float" => [31, 3, 5, 73, 81, 65, 127],
        "widget-menu" => [0, 127, 0, 127, 0, 127, 0],
        "minimap-floor-up" | "widget-up" => [8, 28, 62, 127, 8, 8, 8],
        "minimap-floor-down" => [8, 8, 8, 127, 62, 28, 8],
        "minimap-centre" => [8, 28, 34, 107, 34, 28, 8],
        _ => return None,
    })
}

pub fn icon(rows: [u8; 7]) -> Image {
    let mut pixels = vec![0u8; 20 * 20 * 4];
    let mut pixel = |x: usize, y: usize, value: u8| {
        let start = 4 * (20 * y + x);
        pixels[start..start + 4].copy_from_slice(&[value, value, value.saturating_sub(3), 255]);
    };
    for n in 0..20 {
        pixel(n, 0, 115);
        pixel(0, n, 115);
        pixel(n, 19, 34);
        pixel(19, n, 34);
    }
    for (offset, shade) in [(1, 28), (0, 201)] {
        for (y, bits) in rows.iter().enumerate() {
            for x in 0..7 {
                if bits & (64 >> x) != 0 {
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let tone = if offset == 0 {
                                shade - (y as u8 * 4 + dy as u8 * 10) + 16
                            } else {
                                shade
                            };
                            pixel(3 + x * 2 + dx + offset, 3 + y * 2 + dy + offset, tone);
                        }
                    }
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: 20,
            height: 20,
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starter_toolbar_has_distinct_fallback_icons() {
        use crate::bevy_shell::ui::toolbar::grid;
        let icons: std::collections::HashSet<_> = grid::entries()
            .filter(|(_, id, _)| grid::DEFAULT.contains(id))
            .filter_map(|(label, _, _)| symbol(&grid::key(label)))
            .collect();
        assert_eq!(icons.len(), grid::DEFAULT.len());
    }
    #[test]
    fn battle_quick_filters_have_unique_glyphs() {
        let keys = [
            "players",
            "knight",
            "paladin",
            "druid",
            "sorcerer",
            "monk",
            "summons",
            "npcs",
            "monsters",
            "non-skull",
            "party",
            "guild",
        ];
        let icons: std::collections::HashSet<_> = keys
            .iter()
            .filter_map(|k| symbol(&format!("battle-filter-{k}")))
            .collect();
        assert_eq!(icons.len(), keys.len());
    }
    #[test]
    fn every_toolbar_entry_has_portable_art() {
        use crate::bevy_shell::ui::toolbar::grid;
        for (label, _, _) in grid::entries() {
            assert!(
                symbol(&grid::key(label)).is_some(),
                "missing icon for {label}"
            );
        }
    }

    #[test]
    fn relief_controls_are_distinct_and_leave_other_labels_intact() {
        let set = [
            "control-wheel",
            "control-action-bars",
            "control-task-board",
            "combat-balanced",
            "combat-defensive",
            "combat-offensive",
        ];
        let bitmaps: std::collections::HashSet<_> = set.iter().filter_map(|k| symbol(k)).collect();
        assert_eq!(bitmaps.len(), set.len());
        assert_eq!(symbol("control-store"), None);
        for rows in bitmaps {
            assert_eq!(icon(rows).size(), UVec2::splat(20));
        }
    }
}
