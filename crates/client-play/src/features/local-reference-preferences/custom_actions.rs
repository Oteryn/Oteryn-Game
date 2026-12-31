//! Durable custom actions contain definitions, never connection-local item handles.
use super::{PreferenceError, ReferencePreferences};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ObjectTarget {
    Use,
    Cursor,
    CursorPosition,
    SelfActor,
    CurrentTarget,
    Equip,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CustomAction {
    Unassigned,
    Special {
        action: super::SpecialAction,
    },
    /// Track the status of a named passive ability.
    PassiveStatus {
        ability: crate::play::PassiveAbility,
    },
    ActionBar {
        slot: u32,
    },
    Text {
        text: String,
        send: bool,
    },
    Object {
        definition: u32,
        sub_type: u32,
        target: ObjectTarget,
    },
    /// Read-only tracking, including abilities not yet learned. Never casts a spell.
    Passive {
        cast_index: u32,
    },
    Utility {
        action: super::UtilityAction,
    },
}
impl CustomAction {
    pub fn hotkey_label(&self, key: &str) -> String {
        if matches!(
            self,
            Self::Object {
                target: ObjectTarget::Cursor,
                ..
            }
        ) {
            format!("{key}: (use object with crosshair)")
        } else {
            key.to_owned()
        }
    }

    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Special { .. }
            | Self::Unassigned
            | Self::PassiveStatus { .. }
            | Self::Utility { .. } => true,
            Self::ActionBar { slot } => usize::try_from(*slot).is_ok_and(|slot| {
                (1..=oteryn_client_runtime::spell::ACTION_BAR_SLOTS).contains(&slot)
            }),
            Self::Text { text, .. } => {
                !text.trim().is_empty() && text.len() <= 1020 && !text.contains('\0')
            }
            Self::Object { definition, .. } => *definition > 0,
            Self::Passive { cast_index } => (1..1 << 28).contains(cast_index),
        }
    }
}
impl ReferencePreferences {
    pub fn assign_custom_hotkey(
        &mut self,
        chord: &str,
        action: CustomAction,
    ) -> Result<(), PreferenceError> {
        if self
            .custom_hotkeys
            .contains_key(&chord.trim().to_ascii_uppercase())
        {
            return Err(PreferenceError);
        }
        let mut candidate = self.clone();
        candidate
            .custom_hotkeys
            .insert(chord.trim().to_ascii_uppercase(), action);
        candidate.validate_bindings()?;
        *self = candidate;
        Ok(())
    }
}

impl ReferencePreferences {
    pub(super) fn validate_custom_chords(
        &self,
        primary: &std::collections::BTreeMap<String, String>,
        secondary: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), PreferenceError> {
        super::bindings::validate_custom(self, primary, secondary)
    }
}

/// The chat, help, window and container chords of Tibia Global, bound on a fresh profile. The
/// lens help has no key in OTClient, where Ctrl+H opens the Help channel. The
/// features that held Ctrl+E, Ctrl+O, Ctrl+T, Ctrl+H, Ctrl+M, Ctrl+P, Ctrl+V, Ctrl+K and Ctrl+Y
/// before have no default key now; Global gives them none. So do the guild, the world events and
/// the forge, which held Ctrl+G, Ctrl+N and Ctrl+Shift+F.
pub fn default_custom_hotkeys() -> std::collections::BTreeMap<String, CustomAction> {
    use super::UtilityAction::{
        ChangeCharacter, CloseCurrentChannel, NextChannel, OpenChannelList, OpenHelpChannel,
        PreviousChannel, ShowOptionsHotkeys, ShowPrey, ToggleCreatureHuds, ToggleFullscreen,
        ToggleLensHelp, ToggleManualSortMode, ToggleServerMessages, ToggleSkillsWidget,
        ToggleVipWidget,
    };
    [
        ("CTRL+E", CloseCurrentChannel),
        ("CTRL+M", ToggleServerMessages),
        ("TAB", NextChannel),
        ("SHIFT+TAB", PreviousChannel),
        ("CTRL+O", OpenChannelList),
        ("CTRL+H", OpenHelpChannel),
        ("CTRL+ALT+SHIFT+G", ToggleLensHelp),
        ("CTRL+Y", ShowPrey),
        ("CTRL+P", ToggleVipWidget),
        ("ALT+S", ToggleSkillsWidget),
        ("CTRL+K", ShowOptionsHotkeys),
        ("SHIFT+S", ToggleManualSortMode),
        ("CTRL+G", ChangeCharacter),
        ("CTRL+N", ToggleCreatureHuds),
        ("CTRL+SHIFT+F", ToggleFullscreen),
    ]
    .into_iter()
    .map(|(chord, action)| (chord.to_owned(), CustomAction::Utility { action }))
    .collect()
}

/// Version 1 added the Global chords below to the default custom hotkeys. Version 2 took over
/// OTClient's defaults (`client_options/data_options.lua`), see `adopt_otclient_defaults` and
/// [`super::map_defaults`], and moved the Help channel to Ctrl+H and the battle list to Ctrl+B.
/// Version 3 shows the frame rate and the ping and draws without a limit of its own.
/// Version 4 shows the marks of the NPCs, which every earlier file holds as off.
/// Version 6 added the chords of `GLOBAL_CHORDS_V6`.
pub(super) const PREFERENCES_SCHEMA_VERSION: u32 = 6;
const GLOBAL_CHORDS_V1: [&str; 6] = ["CTRL+M", "CTRL+Y", "CTRL+P", "ALT+S", "CTRL+K", "SHIFT+S"];
const GLOBAL_CHORDS_V6: [&str; 3] = ["CTRL+G", "CTRL+N", "CTRL+SHIFT+F"];

/// Keys that version 2 gave to other bindings, with their earlier chords.
const CHORDS_BEFORE_V2: [(&str, &str); 2] = [
    ("0017-battle-toggle", "ALT+B"),
    ("0151-daily-boost-open", "CTRL+B"),
];

/// The default key of the lens help since version 2.
const LENS_CHORD: &str = "CTRL+ALT+SHIFT+G";

/// Moves the two help actions that are still on their earlier default chords. The lens help stays
/// without a key when the player uses its new one.
fn move_help_chords(
    hotkeys: &mut std::collections::BTreeMap<String, CustomAction>,
    lens_free: bool,
) {
    use super::UtilityAction::{OpenHelpChannel, ToggleLensHelp};
    let utility = |action| CustomAction::Utility { action };
    let (help, lens) = (utility(OpenHelpChannel), utility(ToggleLensHelp));
    if hotkeys.get("CTRL+T") != Some(&help) || hotkeys.get("CTRL+H") != Some(&lens) {
        return;
    }
    hotkeys.remove("CTRL+T");
    hotkeys.insert("CTRL+H".into(), help);
    if lens_free {
        hotkeys.insert(LENS_CHORD.into(), lens);
    }
}

impl ReferencePreferences {
    /// A player's own chord may be one of the new defaults: the earlier defaults stay then.
    fn keep_chords_before_v2(&mut self) {
        if self.validate_bindings().is_ok() {
            return;
        }
        let mut kept = self.clone();
        let presets = kept.hotkey_contexts.presets.values_mut();
        let maps = presets
            .flat_map(|preset| [&mut preset.chat_on.primary, &mut preset.chat_off.primary])
            .chain([&mut kept.keybindings]);
        for map in maps {
            for (id, chord) in CHORDS_BEFORE_V2 {
                map.entry(id.into()).or_insert_with(|| chord.into());
            }
        }
        if kept.validate_bindings().is_ok() {
            *self = kept;
        }
    }

    /// The version 2 chords for the active hotkeys and every saved hotkey profile.
    fn upgrade_to_v2(&mut self) {
        self.keep_chords_before_v2();
        for (name, bindings) in self.hotkey_profiles.clone() {
            let mut profile = self.clone();
            profile.custom_hotkeys = self
                .custom_hotkey_profiles
                .get(&name)
                .cloned()
                .unwrap_or_default();
            profile.action_keys = self
                .bar_hotkey_profiles
                .get(&name)
                .cloned()
                .unwrap_or_default();
            profile.keybindings = bindings;
            profile.keep_chords_before_v2();
            self.hotkey_profiles.insert(name, profile.keybindings);
        }
        let lens_free = !self.uses_chord(LENS_CHORD, "");
        move_help_chords(&mut self.custom_hotkeys, lens_free);
        for hotkeys in self.custom_hotkey_profiles.values_mut() {
            move_help_chords(hotkeys, lens_free);
        }
    }

    /// One-time upgrade of a file that an older client wrote.
    pub(super) fn upgrade_schema(&mut self) {
        // First, because every later step checks the whole key map for conflicts.
        if self.schema_version < 2 {
            self.keep_own_function_keys();
            self.adopt_otclient_defaults();
            self.take_map_defaults();
            // The old default had no looting click; the right click loots since then.
            if self.gameplay.loot_click == 0 {
                self.gameplay.loot_click =
                    super::gameplay::GameplayPreferences::default().loot_click;
            }
            self.upgrade_to_v2();
        }
        if self.schema_version < 3 {
            self.take_frame_defaults();
        }
        if self.schema_version < 4 {
            self.hud_npc_icons = true;
        }
        // The old default was larger than the letters of Tibia's own console.
        if self.schema_version < 5 && self.console_font_px == 14 {
            self.console_font_px = super::defaults::default_console_font();
        }
        // The default keys that moved after version 2 can collide in a newer file as well.
        self.yield_moved_defaults();
        if self.schema_version < 1 {
            self.add_global_chords(&GLOBAL_CHORDS_V1);
        }
        if self.schema_version < 6 {
            self.add_global_chords(&GLOBAL_CHORDS_V6);
        }
        self.schema_version = self.schema_version.max(PREFERENCES_SCHEMA_VERSION);
    }

    /// The file holds every value, so a value that still equals the old default gets the new
    /// one. Any other value is the player's own choice and stays.
    fn adopt_otclient_defaults(&mut self) {
        self.expiry_containers = true;
        self.expiry_inventory = true;
        self.highlight_mouse_target = true;
        self.health_circle = true;
        self.game_window.hotkey_messages = false;
        // The system cursor was the default and excludes the other two choices.
        if self.system_cursor {
            self.system_cursor = false;
            self.animated_cursor = true;
        }
        if self.skills_layout.combat_groups == 0 {
            self.skills_layout.combat_groups =
                crate::play::feature_0274_loyalty_skills::view::ALL_COMBAT_GROUPS;
        }
        if self.status_bar_style == 0 {
            self.status_bar_style = super::defaults::COMPACT_STATUS_BAR;
        }
        if !self.arcs.health && !self.arcs.mana {
            self.arcs.health = true;
            self.arcs.mana = true;
        }
        if self.arcs.opacity == 85 {
            self.arcs.opacity = super::ArcPreferences::default().opacity;
        }
        for row in &mut self.bar_layout.rows {
            row.locked = false;
        }
    }

    /// The keys of the first two bar slots changed from 1 and 2 to F1 and F2. A player who
    /// already uses one of the new keys keeps the old key of that slot in every key map.
    fn keep_own_function_keys(&mut self) {
        for (id, new, old) in [
            ("local-spell-action-bar-spell-1", "F1", "1"),
            ("local-spell-action-bar-spell-2", "F2", "2"),
        ] {
            if !self.uses_chord(new, "") {
                continue;
            }
            let contexts = self
                .hotkey_contexts
                .presets
                .values_mut()
                .flat_map(|preset| [&mut preset.chat_on.primary, &mut preset.chat_off.primary]);
            for map in contexts
                .chain(self.hotkey_profiles.values_mut())
                .chain([&mut self.keybindings])
            {
                map.entry(id.into()).or_insert_with(|| old.into());
            }
        }
    }

    /// The active custom hotkeys and every saved hotkey profile gain each of these Global
    /// chords that no binding of the player already uses. A player binding is never replaced.
    /// A profile saved without custom hotkeys starts from an empty map.
    fn add_global_chords(&mut self, chords: &[&'static str]) {
        let defaults = default_custom_hotkeys();
        let added: Vec<_> = chords
            .iter()
            .filter_map(|chord| Some((*chord, defaults.get(*chord)?.clone())))
            .collect();
        for (chord, action) in &added {
            let _ = self.assign_custom_hotkey(chord, action.clone());
        }
        for (name, bindings) in self.hotkey_profiles.clone() {
            let mut profile = self.clone();
            profile.custom_hotkeys = self
                .custom_hotkey_profiles
                .get(&name)
                .cloned()
                .unwrap_or_default();
            profile.action_keys = self
                .bar_hotkey_profiles
                .get(&name)
                .cloned()
                .unwrap_or_default();
            profile.keybindings = bindings;
            for (chord, action) in &added {
                let _ = profile.assign_custom_hotkey(chord, action.clone());
            }
            self.custom_hotkey_profiles
                .insert(name, profile.custom_hotkeys);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn gift_of_life_custom_binding_validates_and_round_trips() -> Result<(), Box<dyn std::error::Error>>
{
    let record = serde_json::json!({"kind":"passive_status","ability":"GiftOfLife"});
    let mut prefs = ReferencePreferences::default();
    prefs.assign_custom_hotkey("SUPER+ALT+F12", serde_json::from_value(record.clone())?)?;
    assert_eq!(
        serde_json::to_value(&prefs.custom_hotkeys["SUPER+ALT+F12"])?,
        record
    );
    Ok(())
}
