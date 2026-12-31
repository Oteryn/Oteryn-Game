//! Conflict checks include both named chat contexts and custom actions.
use super::*;

pub(super) fn validate_map(
    map: &std::collections::BTreeMap<String, String>,
    secondary: bool,
) -> Result<(), PreferenceError> {
    for (id, value) in map {
        if !(secondary && super::super::bar_hotkeys::extra_action(id).is_some())
            && !REGISTERED_BINDINGS
                .iter()
                .any(|(known, default)| known == id && !default.starts_with("MOUSE"))
        {
            return Err(PreferenceError);
        }
        if !secondary && value.is_empty() && id.starts_with("local-spell-action-bar-spell-") {
            continue;
        }
        let chord = parse(value)?;
        // An action may always get its own first key back.
        let own = !secondary
            && REGISTERED_BINDINGS.iter().any(|(known, default)| {
                known == id && parse(default).is_ok_and(|default| default == chord)
            });
        if !own
            && RESERVED_CHORDS
                .iter()
                .any(|reserved| parse(reserved).is_ok_and(|r| r == chord))
        {
            return Err(PreferenceError);
        }
    }
    Ok(())
}

pub(super) fn validate_effective(
    primary: &std::collections::BTreeMap<String, String>,
    secondary: &std::collections::BTreeMap<String, String>,
) -> Result<(), PreferenceError> {
    validate_map(primary, false)?;
    validate_map(secondary, true)?;
    let mut used = Vec::new();
    for &(id, default) in REGISTERED_BINDINGS {
        if default.starts_with("MOUSE") {
            continue;
        }
        if let Some(value) = effective_chord(primary, id, default) {
            let chord = parse(value)?;
            if used.contains(&chord) {
                return Err(PreferenceError);
            }
            used.push(chord);
        }
        if let Some(value) = secondary.get(id) {
            let chord = parse(value)?;
            if used.contains(&chord) {
                return Err(PreferenceError);
            }
            used.push(chord);
        }
    }
    for (id, value) in secondary {
        if super::super::bar_hotkeys::extra_action(id).is_some() {
            let chord = parse(value)?;
            if used.contains(&chord) {
                return Err(PreferenceError);
            }
            used.push(chord);
        }
    }
    Ok(())
}

pub(in crate::play) fn validate_custom(
    preferences: &ReferencePreferences,
    primary: &std::collections::BTreeMap<String, String>,
    secondary: &std::collections::BTreeMap<String, String>,
) -> Result<(), PreferenceError> {
    if preferences.custom_hotkeys.len() > 64 {
        return Err(PreferenceError);
    }
    let mut used = Vec::new();
    for (value, action) in &preferences.custom_hotkeys {
        let chord = parse(value)?;
        if !action.valid()
            || used.contains(&chord)
            || RESERVED_CHORDS
                .iter()
                .any(|key| parse(key).is_ok_and(|r| r == chord))
        {
            return Err(PreferenceError);
        }
        used.push(chord);
    }
    for &(id, default) in REGISTERED_BINDINGS {
        if default.starts_with("MOUSE") {
            continue;
        }
        if let Some(value) = effective_chord(primary, id, default)
            && used.contains(&parse(value)?)
        {
            return Err(PreferenceError);
        }
    }
    for chord in secondary.values() {
        if used.contains(&parse(chord)?) {
            return Err(PreferenceError);
        }
    }
    Ok(())
}
