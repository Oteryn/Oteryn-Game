//! Local-only preferences whose keys come from the audited client reference surface.
//!
//! These values neither select a protocol capability nor manufacture server-owned panel data.
#[path = "capture_options.rs"]
mod capture_options;
pub use capture_options::ScreenshotPreferences;
#[path = "game_window.rs"]
mod game_window;
pub use game_window::GameWindowPreferences;
#[path = "action_bar.rs"]
mod action_bar;
pub use action_bar::ActionBarPreferences;
#[path = "diagnostics_options.rs"]
mod diagnostics_options;
pub use diagnostics_options::DiagnosticsPreferences;
#[path = "miscellaneous.rs"]
mod miscellaneous;
use crate::map::World;
use crate::play::PlayView;
pub use miscellaneous::MiscellaneousPreferences;
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;
#[path = "arcs.rs"]
mod arcs;
pub use arcs::{ArcLayout, ArcPreferences};
#[path = "basic.rs"]
mod basic;
pub use basic::{BASIC_GROUPS, BasicOptions};
#[path = "bar_hotkeys.rs"]
mod bar_hotkeys;
#[path = "bindings.rs"]
mod bindings;
#[path = "control_input.rs"]
mod controls;
#[path = "frames.rs"]
mod frames;
pub use frames::{FramePacer, FramePreferences};
#[path = "performance.rs"]
mod performance;
pub use performance::{FramePacer as PerformancePacer, PerformanceSettings};
#[path = "gameplay.rs"]
mod gameplay;
#[path = "graphics.rs"]
mod graphics;

#[path = "custom_actions.rs"]
mod custom_actions;
#[path = "custom_dispatch.rs"]
mod custom_dispatch;
#[path = "help.rs"]
pub mod help;
#[path = "localization.rs"]
mod localization;
#[path = "map_defaults.rs"]
mod map_defaults;
#[path = "minimap_transfer.rs"]
mod minimap_transfer;
#[path = "moved_defaults.rs"]
mod moved_defaults;
#[path = "presentation.rs"]
mod presentation;
#[path = "profile_contexts.rs"]
mod profile_contexts;
#[path = "special.rs"]
mod special;
#[path = "utility_actions.rs"]
mod utility_actions;
pub use custom_actions::{CustomAction, ObjectTarget, default_custom_hotkeys};
pub use special::SpecialAction;
pub use utility_actions::UtilityAction;
#[path = "profiles.rs"]
mod profiles;
#[path = "screenshot.rs"]
pub mod screenshot;
#[path = "shortcuts.rs"]
mod shortcuts;

#[path = "status_order.rs"]
mod status_order;
#[path = "store.rs"]
mod store;
#[path = "sync.rs"]
mod sync;
pub use graphics::GraphicsPreferences;
pub use shortcuts::ShortcutEdit;
#[path = "tooltips.rs"]
mod tooltips;
#[path = "ui_geometry.rs"]
mod ui_geometry;
pub use bindings::parse_action_chord;
pub use bindings::{ChordUse, PreferenceBinding, PreferenceInput, preference_bindings};
pub use controls::{ControlPreferences, MousePreset, MouseScheme, MovementKeys, RotationModifier};
#[cfg(bevy_shell)]
pub use gameplay::{RIGHT_CLICK_LOOT, SHIFT_RIGHT_CLICK_LOOT};
pub use help::{HelpTopic, help_text};
pub use presentation::{VipListPreferences, VipSort};
pub use profile_contexts::HotkeyProfiles;
pub use shortcuts::SHORTCUTS;
pub use store::PreferenceStore;
pub use sync::{SettingsPage, SettingsState, WINDOW_ACTIONS};
pub use tooltips::{HoverTooltip, TooltipTarget};
pub use ui_geometry::{FIXED_PIXEL_FONT_PROPERTY, fit_ui_scale, rescale_ui_rect, scale_ui_rect};
#[path = "defaults.rs"]
mod defaults;
use defaults::*;

/// The persisted chat mode of the chat mode button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatMode {
    On,
    Auto,
    Off,
}

// cpkg7 persisted style names before the numeric status-bar settings landed.
fn read_status_bar_style<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u8, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Style {
        Number(u8),
        Name(String),
    }
    match Style::deserialize(input)? {
        Style::Number(value) => Ok(value),
        Style::Name(name) => match name.as_str() {
            "Default" => Ok(0),
            "Compact" => Ok(1),
            "Large" => Ok(2),
            "Parallel" => Ok(3),
            _ => Err(serde::de::Error::custom("unknown status bar style")),
        },
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StashFilterPreferences {
    pub search: String,
    pub category: String,
    pub trader: String,
    pub reverse: bool,
}
/// What orders the rows of a Bestiary or Bosstiary tracker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerSort {
    Name,
    Completion,
    #[default]
    Remaining,
}
/// The row order of a tracker window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackerOrder {
    pub by: TrackerSort,
    pub descending: bool,
}
/// The combat modes of one character, in the numbers the fight mode commands carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedCombatModes {
    pub fight: u8,
    pub chase: u8,
    pub secure: bool,
    /// Known only in a session with expert PvP modes.
    #[serde(default)]
    pub expert: Option<u8>,
}
/// Visual style of the entry screens and in-game interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InterfaceTheme {
    Oteryn,
    Soft,
    #[default]
    Classic,
}

/// Preferences owned entirely by the native client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferencePreferences {
    /// Missing in files written before versioning (0); `read_transfer` upgrades older files.
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub performance: PerformanceSettings,
    #[serde(default)]
    pub stash_stock_order: bool,
    #[serde(default)]
    pub stash_filters: StashFilterPreferences,
    /// The Bestiary tracker, then the Bosstiary tracker.
    #[serde(default)]
    pub tracker_orders: [TrackerOrder; 2],
    #[serde(default)]
    pub outfit_presets: std::collections::BTreeMap<String, ([String; 4], Option<bool>)>,
    /// The familiar of a preset, by the preset's name.
    #[serde(default)]
    pub outfit_familiars: std::collections::BTreeMap<String, String>,
    #[serde(skip)]
    pub miscellaneous: MiscellaneousPreferences,
    #[serde(default)]
    pub hud_layout: crate::play::HudLayout,
    #[serde(default)]
    pub resource_hud: crate::play::ResourceHudOptions,
    #[serde(default = "default_boss_opacity")]
    pub boss_area_opacity: u8,
    /// The size of the minimap's tiles, as `navigate_minimap` steps it.
    #[serde(default = "default_minimap_zoom")]
    pub minimap_zoom: i32,
    #[serde(default)]
    pub action_bar: ActionBarPreferences,
    #[serde(default)]
    pub graphics: GraphicsPreferences,
    #[serde(default)]
    pub game_window: GameWindowPreferences,
    #[serde(default = "enabled")]
    pub tooltips_enabled: bool,
    #[serde(default = "default_tooltip_delay")]
    pub tooltip_delay_ms: u16,
    #[serde(default = "enabled")]
    pub hud_health: bool,
    #[serde(default = "enabled")]
    pub hud_mana: bool,
    #[serde(default = "enabled")]
    pub hud_marks_own: bool,
    #[serde(default = "enabled")]
    pub hud_marks_other: bool,
    #[serde(default)]
    pub hud_npc_icons: bool,
    #[serde(default)]
    pub hud_npc_names: Option<bool>,
    #[serde(default = "default_arc_opacity")]
    pub arc_opacity: u8,
    #[serde(default)]
    pub chat_context_hotkeys: bool,
    #[serde(default)]
    pub chat_drag_locked: bool,
    /// The control buttons under the Store button are folded away.
    #[serde(default)]
    pub toolbar_folded: bool,
    /// The chat mode the character last chose; `None` keeps the console default.
    #[serde(default)]
    pub chat_mode: Option<ChatMode>,
    /// Fight, chase, secure and PvP mode this character last played with; `None` keeps the
    /// server's modes.
    #[serde(default)]
    pub combat_modes: Option<SavedCombatModes>,
    /// The inventory panel was left minimised.
    #[serde(default)]
    pub inventory_minimised: bool,
    #[serde(default)]
    pub manual_hotkey_profile: bool,
    #[serde(default = "enabled")]
    pub confirm_store_purchase: bool,
    #[serde(default = "enabled")]
    pub confirm_copy_link: bool,
    #[serde(default)]
    pub expiry_containers: bool,
    #[serde(default)]
    pub expiry_inventory: bool,
    #[serde(default)]
    pub expiry_unused: bool,
    #[serde(default = "enabled")]
    pub highlight_mouse_target: bool,
    #[serde(default)]
    pub animated_cursor: bool,
    #[serde(default)]
    pub large_cursor: bool,
    #[serde(default = "enabled")]
    pub system_cursor: bool,
    #[serde(default = "default_console_font")]
    pub console_font_px: u16,
    #[serde(default)]
    pub compact_status: bool,
    #[serde(default = "enabled")]
    pub conditions_bar_enabled: bool,
    #[serde(default = "enabled")]
    pub conditions_hud_enabled: bool,
    #[serde(default = "enabled")]
    pub status_panel_visible: bool,
    #[serde(default)]
    pub classic_status_bars: bool,
    #[serde(default = "enabled")]
    pub status_bar_visible: bool,
    #[serde(default = "enabled")]
    pub top_menu_visible: bool,
    #[serde(default)]
    pub status_bar_bottom: bool,
    #[serde(default, deserialize_with = "read_status_bar_style")]
    pub status_bar_style: u8,
    #[serde(default = "enabled")]
    pub status_bar_experience: bool,
    #[serde(default)]
    pub status_bar_skills: [bool; 8],

    #[serde(default)]
    pub skill_order: Vec<u8>,
    #[serde(default)]
    pub condition_order: Vec<u8>,
    #[serde(default)]
    pub special_condition_order: Vec<String>,
    #[serde(default)]
    pub condition_status_hidden: Vec<String>,
    #[serde(default)]
    pub condition_hud_hidden: Vec<String>,
    #[serde(default)]
    pub audio_device: String,
    #[serde(default = "default_opacity")]
    pub effect_opacity: [u8; 3],
    /// Disable TCP small-packet buffering on the next gameplay connection.
    #[serde(default)]
    pub optimise_connection: bool,
    #[serde(default)]
    pub ambient_brightness: u8,
    #[serde(default = "default_foreground_fps")]
    pub foreground_fps: u16,
    #[serde(default = "default_background_fps")]
    pub background_fps: u16,
    #[serde(default)]
    pub language_code: Option<String>,
    #[serde(default)]
    pub console: presentation::ConsolePreferences,
    #[serde(default)]
    pub vip_list: presentation::VipListPreferences,
    #[serde(default)]
    pub gameplay: gameplay::GameplayPreferences,
    #[serde(default = "default_arc_distance")]
    pub arc_distance: u16,
    #[serde(default = "default_arc_size")]
    pub arc_size: u16,
    #[serde(default = "default_hud_names")]
    pub hud_names: [bool; 3],
    #[serde(default = "default_scale")]
    pub interface_scale: u16,
    /// The names, bars and marks of the creatures, in percent of the interface scale.
    #[serde(default = "default_scale")]
    pub creature_info_scale: u16,
    /// The speech over the map, in percent.
    #[serde(default = "default_scale")]
    pub speech_scale: u16,
    /// The damage, healing and experience numbers over the map, in percent.
    #[serde(default = "default_scale")]
    pub value_scale: u16,
    #[serde(default = "enabled")]
    pub cursor_crosshair: bool,
    /// The picture of the crosshair: the corners, the full frame or the moving corners.
    #[serde(default)]
    pub crosshair_style: u8,
    #[serde(default = "default_rotation_modifier")]
    pub rotation_modifier: String,
    #[serde(default)]
    pub swap_mouse_buttons: bool,
    #[serde(default)]
    pub keyboard_delay_ms: u16,
    /// Saved HUD position and size in client pixels; editable through settings transfer.
    #[serde(default = "default_hud_bounds")]
    pub hud_bounds: [u16; 4],
    #[serde(default = "enabled")]
    pub hud_bars: bool,
    #[serde(default = "enabled")]
    pub hud_other_health: bool,
    #[serde(default = "enabled")]
    pub harmony_left: bool,
    #[serde(default = "enabled")]
    pub player_hud_enabled: bool,
    #[serde(default = "enabled")]
    pub other_hud_enabled: bool,

    #[serde(default = "enabled")]
    pub show_effects: bool,
    #[serde(default = "enabled")]
    pub show_lights: bool,
    #[serde(default = "enabled")]
    pub show_harmony: bool,
    #[serde(default = "enabled")]
    pub show_serene: bool,
    #[serde(default = "enabled")]
    pub creature_bars: bool,
    #[serde(default)]
    pub health_circle: bool,
    #[serde(default)]
    pub shortcuts_collapsed: bool,
    #[serde(default = "default_shortcuts")]
    pub shortcut_order: Vec<String>,
    #[serde(default)]
    pub arcs: ArcPreferences,
    #[serde(default)]
    pub frames: FramePreferences,
    #[serde(default)]
    pub screenshots: ScreenshotPreferences,
    /// Highest observed damage and healing since this character last reset the Impact Analyser.
    #[serde(default)]
    pub impact_records: [u32; 2],
    #[serde(default)]
    pub diagnostics: DiagnosticsPreferences,
    #[serde(default)]
    pub archive_bindings: crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings,
    #[serde(default)]
    pub spellbook_filter: crate::play::feature_0287_actor_spell_catalog::view::SpellbookFilter,
    #[serde(default)]
    pub minimap: crate::play::feature_local_minimap::view::MinimapMemory,
    #[serde(default = "shortcuts::default_shortcuts")]
    pub shortcuts: Vec<String>,
    #[serde(default)]
    pub controls: ControlPreferences,
    #[serde(default)]
    pub skills_layout: crate::play::feature_0274_loyalty_skills::view::SkillsLayout,
    #[serde(default)]
    pub active_battle_list: usize,
    #[serde(default)]
    pub action_keys: crate::play::feature_local_spell_action_bar::view::ActionKeys,
    #[serde(default)]
    pub bar_layout: crate::play::feature_local_spell_action_bar::view::BarLayout,
    #[serde(default)]
    pub bar_actions: crate::play::feature_local_spell_action_bar::view::BarActions,
    #[serde(default = "crate::play::feature_0017_attack::view::default_lists")]
    pub battle_lists: Vec<crate::play::feature_0017_attack::view::BattleListPreferences>,
    #[serde(default)]
    pub audio: crate::play::AudioSettings,
    #[serde(default)]
    pub keybindings: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub secondary_keybindings: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub hotkey_contexts: HotkeyProfiles,
    #[serde(default)]
    pub item_hotkeys: crate::play::feature_0179_hotkey_equip::view::ItemHotkeys,
    #[serde(default = "custom_actions::default_custom_hotkeys")]
    pub custom_hotkeys: std::collections::BTreeMap<String, CustomAction>,
    #[serde(default)]
    pub bar_hotkey_profiles: std::collections::BTreeMap<
        String,
        crate::play::feature_local_spell_action_bar::view::ActionKeys,
    >,
    #[serde(default)]
    pub bar_action_profiles: std::collections::BTreeMap<
        String,
        crate::play::feature_local_spell_action_bar::view::BarActions,
    >,
    #[serde(default)]
    pub custom_hotkey_profiles:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, CustomAction>>,
    #[serde(default)]
    pub hotkey_profiles:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    #[serde(default)]
    pub english: bool,
    /// Requested world zoom percentage: more than 100 shows fewer and larger tiles, less than 100
    /// shows fog around the live ones.
    #[serde(default = "default_scale")]
    pub ui_scale: u16,
    #[serde(default = "default_panels")]
    pub visible_panels: Vec<String>,
    /// Ordered Bevy toolbar buttons; None uses the complete built-in registry.
    #[serde(default)]
    pub toolbar_order: Option<Vec<String>>,
    /// Characters the picker lists first, by character id, in the order they were pinned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_characters: Vec<String>,
}
impl Default for ReferencePreferences {
    fn default() -> Self {
        Self {
            schema_version: custom_actions::PREFERENCES_SCHEMA_VERSION,
            performance: PerformanceSettings::default(),
            stash_stock_order: false,
            stash_filters: StashFilterPreferences::default(),
            tracker_orders: Default::default(),
            outfit_presets: Default::default(),
            outfit_familiars: Default::default(),
            miscellaneous: Default::default(),
            boss_area_opacity: default_boss_opacity(),
            minimap_zoom: default_minimap_zoom(),
            graphics: GraphicsPreferences::default(),
            hud_layout: Default::default(),
            resource_hud: Default::default(),
            tooltips_enabled: true,
            tooltip_delay_ms: 500,
            hud_health: true,
            hud_mana: true,
            hud_marks_own: true,
            hud_marks_other: true,
            hud_npc_icons: true,
            hud_npc_names: None,
            arc_opacity: 100,
            chat_context_hotkeys: false,
            chat_drag_locked: false,
            toolbar_folded: false,
            chat_mode: None,
            combat_modes: None,
            inventory_minimised: false,
            manual_hotkey_profile: false,
            confirm_store_purchase: true,
            confirm_copy_link: true,
            expiry_containers: true,
            expiry_inventory: true,
            expiry_unused: false,
            highlight_mouse_target: true,
            animated_cursor: true,
            large_cursor: false,
            system_cursor: false,
            console_font_px: default_console_font(),
            compact_status: false,
            conditions_bar_enabled: true,
            conditions_hud_enabled: true,
            status_panel_visible: true,
            classic_status_bars: false,
            status_bar_visible: true,
            top_menu_visible: true,
            status_bar_bottom: false,
            status_bar_style: COMPACT_STATUS_BAR,
            status_bar_experience: true,
            status_bar_skills: [false; 8],
            skill_order: Vec::new(),
            condition_order: Vec::new(),
            special_condition_order: Vec::new(),
            condition_status_hidden: Vec::new(),
            condition_hud_hidden: Vec::new(),
            audio_device: String::new(),
            effect_opacity: default_opacity(),
            optimise_connection: true,
            ambient_brightness: 0,
            foreground_fps: default_foreground_fps(),
            background_fps: default_background_fps(),
            language_code: None,
            console: Default::default(),
            vip_list: Default::default(),
            action_bar: Default::default(),
            gameplay: gameplay::GameplayPreferences::default(),
            arc_distance: 8,
            arc_size: 3,
            hud_names: default_hud_names(),
            interface_scale: 100,
            creature_info_scale: 100,
            speech_scale: 100,
            value_scale: 100,
            cursor_crosshair: true,
            crosshair_style: 0,
            rotation_modifier: default_rotation_modifier(),
            swap_mouse_buttons: false,
            keyboard_delay_ms: 0,
            hud_bounds: default_hud_bounds(),
            hud_bars: true,
            hud_other_health: true,
            harmony_left: true,
            player_hud_enabled: true,
            other_hud_enabled: true,

            game_window: Default::default(),
            show_effects: true,
            show_lights: true,
            show_harmony: true,
            show_serene: true,
            creature_bars: true,
            health_circle: true,
            shortcuts_collapsed: false,
            shortcut_order: default_shortcuts(),
            spellbook_filter: Default::default(),
            archive_bindings: Default::default(),
            frames: Default::default(),
            screenshots: Default::default(),
            impact_records: [0; 2],
            diagnostics: Default::default(),
            arcs: Default::default(),
            minimap: Default::default(),
            shortcuts: shortcuts::default_shortcuts(),
            controls: ControlPreferences::default(),
            skills_layout: crate::play::feature_0274_loyalty_skills::view::SkillsLayout::default(),
            active_battle_list: Default::default(),
            action_keys: Default::default(),
            bar_layout: Default::default(),
            bar_actions: Default::default(),
            battle_lists: crate::play::feature_0017_attack::view::default_lists(),
            audio: crate::play::AudioSettings::default(),
            keybindings: std::collections::BTreeMap::new(),
            secondary_keybindings: std::collections::BTreeMap::new(),
            hotkey_contexts: HotkeyProfiles::default(),
            item_hotkeys: Default::default(),
            custom_hotkeys: custom_actions::default_custom_hotkeys(),
            bar_hotkey_profiles: std::collections::BTreeMap::new(),
            bar_action_profiles: std::collections::BTreeMap::new(),
            custom_hotkey_profiles: std::collections::BTreeMap::new(),
            hotkey_profiles: std::collections::BTreeMap::new(),
            english: false,
            ui_scale: default_scale(),
            visible_panels: default_panels(),
            toolbar_order: None,
            pinned_characters: Vec::new(),
        }
    }
}
#[path = "preference_validation.rs"]
mod preference_validation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreferenceError;

impl Display for PreferenceError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(tr!("Invalid preferences or conflicting key binding"))
    }
}

impl std::error::Error for PreferenceError {}

#[path = "projection.rs"]
mod projection;
pub(crate) use projection::LocalPlayState;
