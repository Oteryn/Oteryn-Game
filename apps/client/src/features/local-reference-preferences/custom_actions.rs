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
/// features that held Ctrl+E, Ctrl+O, Ctrl+T, Ctrl+H, Ctrl+M, Ctrl+P, Ctrl+V, Ctrl+K and Ctrl+Y
/// before have no default key now; Global gives them none.
pub fn default_custom_hotkeys() -> std::collections::BTreeMap<String, CustomAction> {
    use super::UtilityAction::{
        CloseCurrentChannel, NextChannel, OpenChannelList, OpenHelpChannel, PreviousChannel,
        ShowOptionsHotkeys, ShowPrey, ToggleLensHelp, ToggleManualSortMode, ToggleServerMessages,
        ToggleSkillsWidget, ToggleVipWidget,
    };
    [
        ("CTRL+E", CloseCurrentChannel),
        ("CTRL+M", ToggleServerMessages),
        ("TAB", NextChannel),
        ("SHIFT+TAB", PreviousChannel),
        ("CTRL+O", OpenChannelList),
        ("CTRL+T", OpenHelpChannel),
        ("CTRL+H", ToggleLensHelp),
        ("CTRL+Y", ShowPrey),
        ("CTRL+P", ToggleVipWidget),
        ("ALT+S", ToggleSkillsWidget),
        ("CTRL+K", ShowOptionsHotkeys),
        ("SHIFT+S", ToggleManualSortMode),
    ]
    .into_iter()
    .map(|(chord, action)| (chord.to_owned(), CustomAction::Utility { action }))
    .collect()
}

/// Version 1 added the Global chords below to the default custom hotkeys. Version 2 moved the
/// map options of [`super::map_defaults`] to the defaults of OTClient.
pub(super) const PREFERENCES_SCHEMA_VERSION: u32 = 2;
const GLOBAL_CHORDS_V1: [&str; 6] = ["CTRL+M", "CTRL+Y", "CTRL+P", "ALT+S", "CTRL+K", "SHIFT+S"];

impl ReferencePreferences {
    /// Brings a file of an earlier `schema_version` up to date, each step once.
    pub(super) fn upgrade_schema(&mut self) {
        if self.schema_version < 1 {
            self.add_global_chords();
        }
        if self.schema_version < 2 {
            self.take_map_defaults();
        }
        self.schema_version = self.schema_version.max(PREFERENCES_SCHEMA_VERSION);
    }

    /// One-time upgrade of a file written before `schema_version` 1: the active custom hotkeys
    /// and every saved hotkey profile gain each version 1 Global chord that no binding of the
    /// player already uses. A player binding is never replaced. A profile saved without custom
    /// hotkeys starts from an empty map.
    fn add_global_chords(&mut self) {
        let defaults = default_custom_hotkeys();
        let added: Vec<_> = GLOBAL_CHORDS_V1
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

#[cfg(test)]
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
