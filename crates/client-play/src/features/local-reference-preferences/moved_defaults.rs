//! A binding whose default key is new to an older file gives way to the player's own keys.
use super::{CustomAction, ReferencePreferences, bindings::parse_action_chord};
use std::collections::BTreeMap;

/// The bindings whose default key came after the first saved files, with their earlier default.
/// Ctrl+A of the Animus Mastery selects text now, so it is not given back.
const MOVED: [(&str, &str); 10] = [
    ("0013-paced-movement-keypad-east", ""),
    ("0013-paced-movement-keypad-north", ""),
    ("0013-paced-movement-keypad-south", ""),
    ("0013-paced-movement-keypad-west", ""),
    ("0017-battle-toggle", "ALT+B"),
    ("0072-task-board-open", "CTRL+O"),
    ("0098-quick-loot-nearby", ""),
    ("0148-wheel-allocation-open", ""),
    ("0151-daily-boost-open", "CTRL+B"),
    ("0168-animus-mastery-open", ""),
];

/// The largest number of custom hotkeys a valid file has.
const MAX_CUSTOM: usize = 64;

/// The chords of a key map, without the one of the binding `beside`.
fn chords<'a>(
    map: &'a BTreeMap<String, String>,
    beside: &'a str,
) -> impl Iterator<Item = &'a String> {
    map.iter()
        .filter(move |(id, _)| id.as_str() != beside)
        .map(|(_, chord)| chord)
}

/// A key of the action bar counts before the default key of a feature only as a custom hotkey.
fn keep_bar_key(
    keys: &mut BTreeMap<usize, String>,
    custom: &mut BTreeMap<String, CustomAction>,
    chord: &str,
) {
    let wanted = parse_action_chord(chord);
    let Some(index) = keys
        .iter()
        .find(|(_, value)| parse_action_chord(value) == wanted)
        .map(|(index, _)| *index)
    else {
        return;
    };
    // The file is not checked yet: a damaged slot number stays for the check to refuse.
    if let Some(slot) = index
        .checked_add(1)
        .and_then(|slot| u32::try_from(slot).ok())
        && custom.len() < MAX_CUSTOM
        && !custom.contains_key(chord)
    {
        keys.remove(&index);
        custom.insert(chord.to_owned(), CustomAction::ActionBar { slot });
    }
}

impl ReferencePreferences {
    /// Whether any key map or saved profile binds `chord` to something else than `beside`.
    pub(in crate::play) fn uses_chord(&self, chord: &str, beside: &str) -> bool {
        let wanted = parse_action_chord(chord);
        let contexts = self
            .hotkey_contexts
            .presets
            .values()
            .flat_map(|preset| [&preset.chat_on, &preset.chat_off])
            .flat_map(|context| [&context.primary, &context.secondary]);
        contexts
            .chain([&self.keybindings, &self.secondary_keybindings])
            .chain(self.hotkey_profiles.values())
            .flat_map(|map| chords(map, beside))
            .chain(self.custom_hotkeys.keys())
            .chain(
                self.custom_hotkey_profiles
                    .values()
                    .flat_map(|map| map.keys()),
            )
            .chain(self.action_keys.0.values())
            .chain(
                self.bar_hotkey_profiles
                    .values()
                    .flat_map(|keys| keys.0.values()),
            )
            .any(|used| parse_action_chord(used) == wanted)
    }

    /// The earlier key of a moved binding, or the first free of a row of unused keys.
    fn free_chord(&self, earlier: &str, defaults: &[&str]) -> Option<String> {
        let free = |chord: &str| {
            let wanted = parse_action_chord(chord);
            wanted.is_some()
                && !self.uses_chord(chord, "")
                && !defaults
                    .iter()
                    .any(|default| parse_action_chord(default) == wanted)
        };
        std::iter::once(earlier.to_owned())
            .chain((1..=11).map(|number| format!("CTRL+ALT+SHIFT+F{number}")))
            .find(|chord| free(chord))
    }

    /// The player's own keys stay, and each moved binding in their way takes another key. A file
    /// with such a collision is refused as a whole otherwise, with every setting in it.
    pub(super) fn yield_moved_defaults(&mut self) {
        if self.validate_bindings().is_ok() && self.validate_profiles().is_ok() {
            return;
        }
        let bindings = crate::play::preference_bindings().unwrap_or_default();
        let defaults: Vec<_> = bindings
            .iter()
            .map(|binding| binding.default_chord)
            .collect();
        for (id, earlier) in MOVED {
            let Some(default) = bindings
                .iter()
                .find(|binding| binding.id == id)
                .map(|binding| binding.default_chord)
            else {
                continue;
            };
            if !self.uses_chord(default, id) {
                continue;
            }
            let Some(chord) = self.free_chord(earlier, &defaults) else {
                continue;
            };
            keep_bar_key(&mut self.action_keys.0, &mut self.custom_hotkeys, default);
            for (name, keys) in &mut self.bar_hotkey_profiles {
                let custom = self.custom_hotkey_profiles.entry(name.clone()).or_default();
                keep_bar_key(&mut keys.0, custom, default);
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
                map.entry(id.into()).or_insert_with(|| chord.clone());
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/moved_defaults.rs"]
mod tests;
