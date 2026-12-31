//! OTClient's "Edit Hotkey" window takes a key away from another action button or custom hotkey,
//! but never from the client's own key bindings (`logics/ActionHotkeys.lua`).
use super::super::{CustomAction, bar_hotkeys};
use super::*;
use std::collections::BTreeMap;

type KeyMap = BTreeMap<String, String>;

const BAR_SLOT: &str = "local-spell-action-bar-spell-";

/// Who already answers to a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordUse {
    ActionBar,
    Custom,
    Keybind,
}

fn same(value: &str, chord: Chord) -> bool {
    parse(value).is_ok_and(|other| other == chord)
}

impl ReferencePreferences {
    fn all_key_maps(&self) -> Vec<(&KeyMap, &KeyMap)> {
        let mut maps = vec![(&self.keybindings, &self.secondary_keybindings)];
        for preset in self.hotkey_contexts.presets.values() {
            for context in [&preset.chat_on, &preset.chat_off] {
                maps.push((&context.primary, &context.secondary));
            }
        }
        maps
    }

    /// What else uses `chord`, or `None` when the bar slot `id` can simply take it.
    pub fn chord_use(&self, id: &str, chord: &str) -> Option<ChordUse> {
        let chord = parse(chord).ok()?;
        if RESERVED_CHORDS.iter().any(|value| same(value, chord)) {
            return Some(ChordUse::Keybind);
        }
        for (primary, secondary) in self.all_key_maps() {
            for &(other, default) in REGISTERED_BINDINGS {
                if other.starts_with(BAR_SLOT) || default.starts_with("MOUSE") {
                    continue;
                }
                // The default key of a feature stays its own, as the bar's validation demands.
                if !unbound_by_default(other) && same(default, chord)
                    || primary.get(other).is_some_and(|value| same(value, chord))
                    || secondary.get(other).is_some_and(|value| same(value, chord))
                {
                    return Some(ChordUse::Keybind);
                }
            }
            if secondary
                .iter()
                .any(|(other, value)| !other.starts_with(BAR_SLOT) && same(value, chord))
            {
                return Some(ChordUse::Keybind);
            }
        }
        let own = |slot: u32| id == format!("{BAR_SLOT}{slot}");
        for (value, action) in &self.custom_hotkeys {
            if same(value, chord) {
                match action {
                    CustomAction::Utility { .. } => return Some(ChordUse::Keybind),
                    CustomAction::ActionBar { slot } if own(*slot) => {}
                    CustomAction::ActionBar { .. } => return Some(ChordUse::ActionBar),
                    _ => return Some(ChordUse::Custom),
                }
            }
        }
        let by_slot_key = self
            .action_keys
            .0
            .iter()
            .any(|(slot, value)| same(value, chord) && !u32::try_from(slot + 1).is_ok_and(own));
        let by_map = |(primary, secondary): (&KeyMap, &KeyMap)| {
            REGISTERED_BINDINGS
                .iter()
                .filter(|(other, _)| other.starts_with(BAR_SLOT) && *other != id)
                .any(|&(other, default)| {
                    effective_chord(primary, other, default).is_some_and(|value| same(value, chord))
                })
                || secondary.iter().any(|(other, value)| {
                    other.starts_with(BAR_SLOT) && other != id && same(value, chord)
                })
        };
        // A later slot takes the key in every chat mode of every preset (`take_chord`).
        let elsewhere = bar_hotkeys::extra_slot(id).is_some()
            && self
                .hotkey_contexts
                .presets
                .iter()
                .flat_map(|(name, preset)| {
                    [(true, &preset.chat_on), (false, &preset.chat_off)]
                        .map(|(chat_on, context)| (name, chat_on, context))
                })
                .any(|(name, chat_on, context)| {
                    // The edited set is in the maps above; its copy here can be older.
                    let edited = *name == self.hotkey_contexts.selected
                        && chat_on == self.hotkey_contexts.chat_on;
                    !edited && by_map((&context.primary, &context.secondary))
                });
        (by_slot_key || by_map((&self.keybindings, &self.secondary_keybindings)) || elsewhere)
            .then_some(ChordUse::ActionBar)
    }

    /// Gives the bar slot `id` this key and leaves its former owner without one.
    pub fn take_chord(&mut self, id: &str, chord: &str) -> Result<(), PreferenceError> {
        let wanted = parse(chord)?;
        if self.chord_use(id, chord) == Some(ChordUse::Keybind) {
            return Err(PreferenceError);
        }
        let mut candidate = self.clone();
        candidate
            .custom_hotkeys
            .retain(|value, _| !same(value, wanted));
        candidate
            .action_keys
            .0
            .retain(|_, value| !same(value, wanted));
        let release = |primary: &mut BTreeMap<String, String>,
                       secondary: &mut BTreeMap<String, String>| {
            for &(other, default) in REGISTERED_BINDINGS {
                if other.starts_with(BAR_SLOT)
                    && other != id
                    && effective_chord(primary, other, default)
                        .is_some_and(|value| same(value, wanted))
                {
                    primary.insert(other.to_owned(), String::new());
                }
            }
            secondary.retain(|other, value| !(other.starts_with(BAR_SLOT) && same(value, wanted)));
        };
        release(
            &mut candidate.keybindings,
            &mut candidate.secondary_keybindings,
        );
        // The later slots answer in every chat mode, so the key has to be free in all of them.
        if bar_hotkeys::extra_slot(id).is_some() {
            for preset in candidate.hotkey_contexts.presets.values_mut() {
                for context in [&mut preset.chat_on, &mut preset.chat_off] {
                    release(&mut context.primary, &mut context.secondary);
                }
            }
        }
        candidate.rebind(id, chord)?;
        *self = candidate;
        Ok(())
    }

    /// Leaves the bar slot `id` without any key that works in this chat mode.
    pub fn clear_chord(&mut self, id: &str, chat_on: bool) -> Result<(), PreferenceError> {
        let kept = |chord: &str| chat_on && bar_hotkeys::typed_in_chat(chord);
        let mut candidate = self.clone();
        candidate.secondary_keybindings.remove(id);
        if bar_hotkeys::extra_slot(id).is_some() {
            candidate.rebind(id, "")?;
        } else {
            let slot = id
                .strip_prefix(BAR_SLOT)
                .and_then(|slot| slot.parse::<u32>().ok())
                .ok_or(PreferenceError)?;
            candidate.custom_hotkeys.retain(|chord, action| {
                kept(chord)
                    || !matches!(action, CustomAction::ActionBar { slot: bound } if *bound == slot)
            });
            candidate
                .action_keys
                .0
                .retain(|index, chord| kept(chord) || u32::try_from(index + 1).ok() != Some(slot));
            candidate.keybindings.insert(id.to_owned(), String::new());
            candidate.validate_bindings()?;
        }
        *self = candidate;
        Ok(())
    }
}
