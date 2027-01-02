//! Default chords of the feature registrations: the one source every key handler reads.
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

include!(concat!(env!("OUT_DIR"), "/registered_keys.rs"));

/// The key code that stands for the "back" button of the mouse.
pub const MOUSE_BACK: u16 = 232;
/// The key code that stands for the "forward" button of the mouse.
pub const MOUSE_FORWARD: u16 = 233;

/// The default chord of a supported key registration, upper case.
#[must_use]
pub fn default_chord(id: &str) -> Option<&'static str> {
    REGISTERED_KEYS
        .iter()
        .find_map(|&(known, chord)| (known == id).then_some(chord))
}

/// Whether `events` hold a fresh press of exactly the chord registered for `id`. The settings
/// router hands a rebound key over as this chord, so the player's own binding arrives here too.
#[must_use]
pub fn pressed(id: &str, events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| {
        matches!(event, NormalizedInputEvent::Key {
            code, state: ButtonState::Pressed, modifiers, repeat: false,
        } if default_chord(id).and_then(parse) == Some((*code, *modifiers)))
    })
}

/// The fresh press of the chord registered for `id`, for entry points that share a key handler
/// without depending on the player's own binding.
#[must_use]
pub fn press(id: &str) -> Option<NormalizedInputEvent> {
    let (code, modifiers) = default_chord(id).and_then(parse)?;
    Some(NormalizedInputEvent::Key {
        code,
        modifiers,
        state: ButtonState::Pressed,
        repeat: false,
    })
}

/// Parses a physical chord such as `CTRL+SHIFT+D`.
#[must_use]
pub fn parse(value: &str) -> Option<(KeyCode, Modifiers)> {
    let upper = value.trim().to_ascii_uppercase();
    let mut modifiers = Modifiers::NONE;
    let mut code = None;
    for part in upper.split('+') {
        let modifier = match part {
            "CTRL" => Some(Modifier::Control),
            "SHIFT" => Some(Modifier::Shift),
            "ALT" => Some(Modifier::Alt),
            "SUPER" => Some(Modifier::Super),
            _ => None,
        };
        if let Some(modifier) = modifier {
            if modifiers.contains(modifier) {
                return None;
            }
            modifiers = modifiers.with(modifier);
            continue;
        }
        if code.is_some() {
            return None;
        }
        let number = match part {
            "BACKSPACE" => 42,
            "INSERT" => 73,
            "HOME" => 74,
            "PAGEUP" => 75,
            "DELETE" => 76,
            "END" => 77,
            "PAGEDOWN" => 78,
            "ARROWUP" => 82,
            "ARROWDOWN" => 81,
            "ARROWLEFT" => 80,
            "ARROWRIGHT" => 79,
            "ESCAPE" => 41,
            "ENTER" => 40,
            "KEYPADENTER" | "NUMPADENTER" => 88,
            "KEYPAD0" | "NUMPAD0" => 98,
            "KEYPAD1" | "NUMPAD1" => 89,
            "KEYPAD2" | "NUMPAD2" => 90,
            "KEYPAD3" | "NUMPAD3" => 91,
            "KEYPAD4" | "NUMPAD4" => 92,
            "KEYPAD5" | "NUMPAD5" => 93,
            "KEYPAD6" | "NUMPAD6" => 94,
            "KEYPAD7" | "NUMPAD7" => 95,
            "KEYPAD8" | "NUMPAD8" => 96,
            "KEYPAD9" | "NUMPAD9" => 97,
            // The side buttons of the mouse act as keys; no keyboard sends these two codes.
            "MOUSE4" => MOUSE_BACK,
            "MOUSE5" => MOUSE_FORWARD,
            "SPACE" => 44,
            "TAB" => 43,
            "0" => 39,
            key if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() => {
                u16::from(key.as_bytes()[0] - b'A') + 4
            }
            key if key.len() == 1 && matches!(key.as_bytes()[0], b'1'..=b'9') => {
                u16::from(key.as_bytes()[0] - b'1') + 30
            }
            key if key.starts_with('F') => {
                let n = key[1..].parse::<u16>().ok()?;
                if !(1..=12).contains(&n) {
                    return None;
                }
                57 + n
            }
            _ => return None,
        };
        code = Some(KeyCode::new(number).ok()?);
    }
    Some((code?, modifiers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_registered_key_is_its_own_chord_and_ignores_every_other_modifier()
    -> Result<(), Box<dyn std::error::Error>> {
        for &(id, chord) in REGISTERED_KEYS {
            if chord.starts_with("MOUSE") {
                continue;
            }
            let (code, modifiers) = parse(chord).ok_or(chord)?;
            let press = |modifiers, state, repeat| {
                let event = NormalizedInputEvent::Key {
                    code,
                    modifiers,
                    state,
                    repeat,
                };
                pressed(id, &[event])
            };
            assert!(press(modifiers, ButtonState::Pressed, false), "{id}");
            assert!(!press(modifiers, ButtonState::Pressed, true), "{id} repeat");
            assert!(!press(modifiers, ButtonState::Released, false), "{id} up");
            for extra in [
                Modifier::Control,
                Modifier::Shift,
                Modifier::Alt,
                Modifier::Super,
            ] {
                if !modifiers.contains(extra) {
                    let more = modifiers.with(extra);
                    assert!(!press(more, ButtonState::Pressed, false), "{id} {extra:?}");
                }
            }
            for &(other, second) in REGISTERED_KEYS {
                assert!(
                    other == id || parse(second) != Some((code, modifiers)),
                    "{id} and {other} share {chord}"
                );
            }
        }
        Ok(())
    }
}
