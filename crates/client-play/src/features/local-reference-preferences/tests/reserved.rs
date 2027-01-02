#[test]
fn unregistered_and_sibling_chords_are_reserved() -> Result<(), Box<dyn std::error::Error>> {
    for chord in [
        "CTRL+G",
        "ENTER",
        "KEYPADENTER",
        "CTRL+SHIFT+G",
        "CTRL+SHIFT+L",
        "CTRL+P",
    ] {
        let mut preferences = crate::play::ReferencePreferences::default();
        assert!(
            preferences.rebind("0009-highscores-open", chord).is_err(),
            "{chord}"
        );
    }
    Ok(())
}

#[test]
fn an_action_gets_its_own_reserved_default_back() -> Result<(), Box<dyn std::error::Error>> {
    for id in [
        "0037-depot-open",
        "0042-party-open",
        "0007-chat-temporary-on",
    ] {
        let binding = crate::play::preference_bindings()?
            .into_iter()
            .find(|binding| binding.id == id)
            .ok_or(id)?;
        let mut preferences = crate::play::ReferencePreferences::default();
        preferences.rebind(id, "CTRL+ALT+SHIFT+F6")?;
        preferences.rebind(id, binding.default_chord)?;
        assert_eq!(preferences.binding_chord(&binding), binding.default_chord);
        assert!(
            preferences
                .rebind_secondary("0009-highscores-open", binding.default_chord)
                .is_err()
        );
    }
    Ok(())
}
