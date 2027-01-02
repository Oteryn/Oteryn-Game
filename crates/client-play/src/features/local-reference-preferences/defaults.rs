use super::*;

/// The "Compact" entry of the status bar styles.
pub(super) const COMPACT_STATUS_BAR: u8 = 1;

pub(super) fn enabled() -> bool {
    true
}

pub(super) fn default_tooltip_delay() -> u16 {
    500
}

pub(super) fn default_arc_opacity() -> u8 {
    100
}

/// The size of the letters in Tibia's own console.
pub(super) fn default_console_font() -> u16 {
    oteryn_client_ui::chat::ConsoleDisplay::default().font_px
}

pub(super) fn default_arc_distance() -> u16 {
    8
}
pub(super) fn default_arc_size() -> u16 {
    3
}

pub(super) fn default_hud_names() -> [bool; 3] {
    [true; 3]
}

pub(super) fn default_shortcuts() -> Vec<String> {
    WINDOW_ACTIONS
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .collect()
}

pub(super) fn default_hud_bounds() -> [u16; 4] {
    [8, 8, 900, 40]
}

pub(super) fn default_scale() -> u16 {
    100
}

pub(super) fn default_rotation_modifier() -> String {
    "CTRL".into()
}

pub(super) fn default_panels() -> Vec<String> {
    ["battle", "chat", "inventory", "minimap"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

pub(super) const PANEL_IDS: &[&str] = &[
    "battle",
    "bestiary-tracker",
    "bosstiary",
    "bosstiary-tracker",
    "chat",
    "guild",
    "hireling",
    "imbuement",
    "inventory",
    "market",
    "minimap",
    "npc-shop",
    "party",
    "prey",
    "quest-log",
    "stash",
    "task-board",
    "trade",
    "vip",
    "wheel",
];

pub(super) fn default_boss_opacity() -> u8 {
    100
}
pub(super) fn default_minimap_zoom() -> i32 {
    1
}
pub(super) fn default_opacity() -> [u8; 3] {
    [100; 3]
}
pub(super) fn default_foreground_fps() -> u16 {
    0
}
pub(super) fn default_background_fps() -> u16 {
    15
}
