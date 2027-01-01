//! The layout constants that the build script reads from the bundled OTUI files.
include!(concat!(env!("OUT_DIR"), "/sidebar.rs"));

#[cfg(test)]
mod tests {
    use crate::bevy_shell::ui::window_layout::WINDOWS;
    use std::collections::BTreeSet;

    /// Geometry that the client computes with. A plain size, gap or colour belongs in
    /// the section `look` of `ui.json`, the size of a window in `sizes`. `BATTLE_H`,
    /// `SELECTOR_H`, `SKILLS_H` and `VIP_H` give the body of a docked widget its first height;
    /// the rules of the same widgets set the frame.
    const GEOMETRY: &str = "
        ANALYSER_H BAR_LEFT BAR_RIGHT BATTLE_FIRST BATTLE_H BATTLE_TOP BOSS_CARD_H BOSS_CARD_W
        CD_ICON_HEIGHT CD_WIDTH CELL CHANNELS CHANNEL_SIZES CHAT_INPUT_BOTTOM
        CHAT_INPUT_HEIGHT CHAT_TAB_BUTTON CHAT_TAB_HEIGHT CHAT_TAB_WIDTH CHAT_TOOL_SIZE COMBAT
        COMBAT_GAP COMMUNICATION CYCLO_CELL_H CYCLO_CELL_W CYCLO_GLYPH_W CYCLO_ROUTES
        CYCLO_SELECTED CYCLO_STRIP_H FILTER_H FILTER_SEPARATOR FILTER_SPACER FILTER_TOP GAP
        GAUGE_H GRAPH_H GRAPH_W GRID_TOP HOTKEY_RIGHT HOTKEY_TOP HP_H HP_W ICON_H ICON_SIZE
        ICON_W INVENTORY IN_BUTTON MAP_BORDER MAP_BUTTON MAP_GAP MAP_H MAP_LEFT MAP_TOP MAP_W
        MENU_W OUT_BUTTON PARAM_BOTTOM PARAM_LEFT PARAM_RIGHT PROGRESS REPORT_HEADER
        REWARD_CELL REWARD_GAP REWARD_PADDING REWARD_TIER ROSE ROSE_GAP RULEVIOLATION
        SCROLL_BOTTOM SCROLL_RIGHT SCROLL_SIZE SCROLL_STEP SCROLL_TOP SCROLL_W
        SELECTOR_BUTTON_H SELECTOR_BUTTON_W SELECTOR_H SELECTOR_X SELECTOR_Y SKILLS_H SLOT_GAP
        SLOT_SIZE SMALL STORE_H STORE_LEFT STORE_TOP STORE_W TRACK_H VALUE_W VIP_H VITAL_GAP
        VITAL_H VITAL_TOP
    ";
    /// Windows of other crates that still read a size here, with their id in the section `sizes`
    /// of `ui.json`.
    const WINDOW_COPIES: [(&str, &str, [f32; 2]); 10] = [
        ("CYCLOPEDIA", "cyclopedia", super::CYCLOPEDIA),
        ("HIGHSCORES", "highscores", super::HIGHSCORES),
        ("IMBUING", "imbuing", super::IMBUING),
        ("MARKET", "market", super::MARKET),
        ("OUTFIT", "outfit", super::OUTFIT),
        ("PREY", "prey", super::PREY),
        ("REWARDWALL", "reward_wall", super::REWARDWALL),
        ("STORE", "store", super::STORE),
        (
            "UNJUSTIFIEDPOINTS",
            "unjustified_points",
            super::UNJUSTIFIEDPOINTS,
        ),
        ("WHEEL", "wheel", super::WHEEL),
    ];

    #[test]
    fn no_look_value_is_also_a_build_constant() {
        let found: BTreeSet<&str> = include_str!(concat!(env!("OUT_DIR"), "/sidebar.rs"))
            .split("pub const ")
            .skip(1)
            .filter_map(|rest| Some(rest.split_once(':')?.0.trim()))
            // Captions, clicks and the order of the console tools are not sizes.
            .filter(|name| !["_CAPTIONS", "_CLICKS", "_ORDER"].iter().any(|end| name.ends_with(end)))
            .collect();
        let expected: BTreeSet<&str> = GEOMETRY
            .split_whitespace()
            .chain(WINDOW_COPIES.map(|(name, ..)| name))
            .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn the_remaining_window_copies_agree_with_the_window_sizes() {
        // An imported OTUI tree changes the constants only.
        if option_env!("OTERYN_OTUI_ROOT").is_some() {
            return;
        }
        for (name, id, [width, height]) in WINDOW_COPIES {
            let window = WINDOWS.iter().find(|(known, _)| *known == id);
            let size = window.map(|(_, size)| (size.width, size.height.unwrap_or(height)));
            assert_eq!(size, Some((width, height)), "{name}");
        }
    }
}
