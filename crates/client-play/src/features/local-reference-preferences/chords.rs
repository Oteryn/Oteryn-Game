//! Physical chord parsing shared by settings input and validation.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chord(pub(super) KeyCode, pub(super) Modifiers);

pub(super) fn parse(value: &str) -> Result<Chord, PreferenceError> {
    oteryn_client_ui::registered_key::parse(value)
        .map(|(code, modifiers)| Chord(code, modifiers))
        .ok_or(PreferenceError)
}

#[cfg(any(test, feature = "test-support"))]
mod audit_tests {
    use super::*;
    use oteryn_input_actions::Modifier;
    #[test]
    fn global_navigation_and_keypad_keys_rebind_and_route() -> Result<(), Box<dyn std::error::Error>>
    {
        use oteryn_input_actions::ButtonState;
        for (name, physical) in [
            ("Home", 74),
            ("End", 77),
            ("Insert", 73),
            ("Delete", 76),
            ("PageUp", 75),
            ("PageDown", 78),
            ("Backspace", 42),
            ("Keypad0", 98),
            ("Keypad2", 90),
            ("Keypad4", 92),
            ("Keypad5", 93),
            ("Keypad6", 94),
            ("Keypad8", 96),
            ("Numpad0", 98),
            ("Numpad2", 90),
            ("Numpad4", 92),
            ("Numpad5", 93),
            ("Numpad6", 94),
            ("Numpad8", 96),
        ] {
            let mut preferences = ReferencePreferences::default();
            let chord = format!("SUPER+{name}");
            preferences.rebind("0009-highscores-open", &chord)?;
            let binding = preference_bindings()?
                .into_iter()
                .find(|binding| binding.id == "0009-highscores-open")
                .ok_or("binding")?;
            assert_eq!(
                preferences.binding_chord(&binding),
                chord.to_ascii_uppercase()
            );
            let event = NormalizedInputEvent::Key {
                code: KeyCode::new(physical)?,
                modifiers: Modifiers::one(Modifier::Super),
                state: ButtonState::Pressed,
                repeat: false,
            };
            assert!(
                oteryn_client_ui::highscores::open_key(&preferences.route_input(&[event])?),
                "{name}"
            );
        }
        Ok(())
    }
}
