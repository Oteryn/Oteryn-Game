//! Key editing for all action-bar slots of the existing cg-options action-bar implementation.
use super::{CustomAction, PreferenceBinding, PreferenceError, ReferencePreferences};
use oteryn_client_runtime::spell::ACTION_BAR_SLOTS;

pub(super) fn extra_slot(id: &str) -> Option<u32> {
    let suffix = id.strip_prefix("local-spell-action-bar-spell-")?;
    if suffix.starts_with(['0', '+']) {
        return None;
    }
    suffix.parse::<u32>().ok().filter(|slot| {
        usize::try_from(*slot).is_ok_and(|slot| (5..=ACTION_BAR_SLOTS).contains(&slot))
    })
}
/// What a row without a registered chord runs: a later bar slot or a utility action.
pub(super) fn extra_action(id: &str) -> Option<CustomAction> {
    extra_slot(id)
        .map(|slot| CustomAction::ActionBar { slot })
        .or_else(|| {
            super::UtilityAction::of_binding(id).map(|action| CustomAction::Utility { action })
        })
}
pub(super) fn extra_bindings() -> Vec<PreferenceBinding> {
    static IDS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        (5..=ACTION_BAR_SLOTS)
            .map(|slot| format!("local-spell-action-bar-spell-{slot}"))
            .collect()
    })
    .iter()
    .filter(|id| extra_slot(id).is_some())
    .map(|id| PreferenceBinding {
        id: id.as_str(),
        default_chord: "",
    })
    .collect()
}
impl PreferenceBinding {
    /// Slots after the four registered spell keys store primary chords in the action bar.
    pub fn is_extra_action_bar_slot(&self) -> bool {
        extra_slot(self.id).is_some()
    }
    pub fn label(&self) -> String {
        if let Some(slot) = self
            .id
            .strip_prefix("local-spell-action-bar-spell-")
            .and_then(|slot| slot.parse::<usize>().ok())
            .filter(|slot| (1..=ACTION_BAR_SLOTS).contains(slot))
        {
            format!(
                "Action bar row {} / slot {}",
                (slot - 1) / 50 + 1,
                (slot - 1) % 50 + 1
            )
        } else {
            self.id.to_owned()
        }
    }
}
impl ReferencePreferences {
    #[cfg(bevy_shell)]
    pub fn legacy_action_chord(&self, slot: usize, chat_on: bool) -> Option<&str> {
        let chord = self.action_keys.0.get(&slot)?;
        let (code, modifiers) = super::bindings::parse_action_chord(chord)?;
        (!chat_on || !chat_typing_chord(code, modifiers)).then_some(chord.as_str())
    }

    pub(super) fn bar_slot_chord(&self, slot: u32) -> &str {
        let key = usize::try_from(slot)
            .ok()
            .and_then(|value| value.checked_sub(1));
        key.and_then(|key| self.action_keys.0.get(&key))
            .map(String::as_str)
            .unwrap_or_else(|| {
                self.custom_hotkeys
                    .iter()
                    .find_map(|(chord, action)| {
                        matches!(action, CustomAction::ActionBar { slot: bound } if *bound == slot)
                            .then_some(chord.as_str())
                    })
                    .unwrap_or("")
            })
    }
    pub(super) fn rebind_bar_slot(
        &mut self,
        slot: u32,
        chord: &str,
    ) -> Result<(), PreferenceError> {
        let mut candidate = self.clone();
        candidate.custom_hotkeys.retain(|_, action| !matches!(action, CustomAction::ActionBar { slot: bound } if *bound == slot));
        let index = usize::try_from(slot)
            .ok()
            .and_then(|value| value.checked_sub(1))
            .ok_or(PreferenceError)?;
        let chord = chord.trim().to_ascii_uppercase();
        if !chord.is_empty() {
            candidate.action_keys.0.insert(index, chord);
        } else {
            candidate.action_keys.0.remove(&index);
        }
        candidate.validate_bindings()?;
        *self = candidate;
        Ok(())
    }
}

fn chat_typing_chord(
    code: oteryn_input_actions::KeyCode,
    modifiers: oteryn_input_actions::Modifiers,
) -> bool {
    use oteryn_input_actions::Modifier;
    // Letters, digits, space and the numpad digits (89-98).
    ((4..=39).contains(&code.get()) || code.get() == 44 || (89..=98).contains(&code.get()))
        && ![Modifier::Control, Modifier::Alt, Modifier::Super]
            .iter()
            .any(|modifier| modifiers.contains(*modifier))
}

/// Whether the chat takes this key as text while it is on, so only the chat-off mode acts on it.
pub(super) fn typed_in_chat(chord: &str) -> bool {
    super::bindings::parse_action_chord(chord)
        .is_some_and(|(code, modifiers)| chat_typing_chord(code, modifiers))
}

pub(super) fn routed_action(
    preferences: &ReferencePreferences,
    code: oteryn_input_actions::KeyCode,
    modifiers: oteryn_input_actions::Modifiers,
    chat_on: bool,
) -> Option<CustomAction> {
    if chat_on && chat_typing_chord(code, modifiers) {
        return None;
    }
    let matches = |key: &str| super::bindings::parse_action_chord(key) == Some((code, modifiers));
    preferences
        .custom_hotkeys
        .iter()
        .find(|(key, _)| matches(key))
        .map(|(_, action)| action.clone())
        .or_else(|| {
            preferences
                .action_keys
                .0
                .iter()
                .find(|(_, key)| matches(key))
                .and_then(|(slot, _)| u32::try_from(slot + 1).ok())
                .map(|slot| CustomAction::ActionBar { slot })
        })
        .or_else(|| {
            let (_, secondary) = preferences.binding_maps(chat_on).ok()?;
            secondary
                .iter()
                .find_map(|(id, chord)| extra_action(id).filter(|_| matches(chord)))
        })
}

/// The keys of the walking itself: the letters and arrows stand for them already.
fn walks(id: &str) -> bool {
    id.starts_with("0013-paced-movement-") || id.starts_with("0371-diagonal-movement-")
}

impl ReferencePreferences {
    /// Whether the player gave exactly this key to an action. Such a key is no walking letter,
    /// no turn and no step of the minimap; the default key of a feature still gives way to them.
    pub fn chosen_chord(
        &self,
        code: oteryn_input_actions::KeyCode,
        modifiers: oteryn_input_actions::Modifiers,
        chat_on: bool,
    ) -> bool {
        let wanted = Some((code, modifiers));
        routed_action(self, code, modifiers, chat_on).is_some()
            || self
                .binding_maps(chat_on)
                .is_ok_and(|(primary, secondary)| {
                    primary
                        .iter()
                        .chain(secondary)
                        .filter(|(id, _)| !walks(id))
                        .any(|(_, chord)| super::bindings::parse_action_chord(chord) == wanted)
                })
    }

    /// Whether this key still runs the action it came with, which the player never chose.
    pub(super) fn untouched_default(
        &self,
        code: oteryn_input_actions::KeyCode,
        modifiers: oteryn_input_actions::Modifiers,
    ) -> bool {
        let wanted = Some((code, modifiers));
        super::default_custom_hotkeys()
            .iter()
            .find(|(chord, _)| super::bindings::parse_action_chord(chord) == wanted)
            .is_some_and(|(chord, action)| self.custom_hotkeys.get(chord) == Some(action))
    }

    /// The same for a written key as `ALT+HOME`.
    pub fn chosen_key(&self, chord: &str, chat_on: bool) -> bool {
        super::bindings::parse_action_chord(chord)
            .is_some_and(|(code, modifiers)| self.chosen_chord(code, modifiers, chat_on))
    }

    /// The utility action that a written key runs.
    pub fn utility_of_key(&self, chord: &str, chat_on: bool) -> Option<super::UtilityAction> {
        let (code, modifiers) = super::bindings::parse_action_chord(chord)?;
        match routed_action(self, code, modifiers, chat_on)? {
            CustomAction::Utility { action } => Some(action),
            _ => None,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn chat_mode_keeps_numpad_digits_for_typing() -> Result<(), PreferenceError> {
    use oteryn_input_actions::{KeyCode, Modifiers};
    let mut preferences = ReferencePreferences::default();
    preferences
        .custom_hotkeys
        .insert("NUMPAD5".into(), CustomAction::Unassigned);
    let code = KeyCode::new(93).map_err(|_| PreferenceError)?;
    assert!(routed_action(&preferences, code, Modifiers::NONE, false).is_some());
    assert_eq!(
        routed_action(&preferences, code, Modifiers::NONE, true),
        None
    );
    Ok(())
}
