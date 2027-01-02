//! A key the player gave to an action runs that action: it is no walking letter and no turn.
use crate::play::{
    ChordUse, CustomAction, MovementKeys, ReferencePreferences, RotationModifier, SettingsState,
    UtilityAction,
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use std::time::Duration;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn say(text: &str) -> CustomAction {
    CustomAction::Text {
        text: text.into(),
        send: true,
    }
}

/// The key as it leaves the walking translation, chat off.
fn pressed(
    settings: &mut SettingsState,
    code: u16,
    modifiers: Modifiers,
) -> Result<(u16, Modifiers)> {
    let events = settings.control_events_at(
        &[
            NormalizedInputEvent::DeviceLost,
            NormalizedInputEvent::Key {
                code: KeyCode::new(code)?,
                state: ButtonState::Pressed,
                modifiers,
                repeat: false,
            },
        ],
        false,
        Duration::ZERO,
    );
    events
        .iter()
        .find_map(|event| match event {
            NormalizedInputEvent::Key {
                code, modifiers, ..
            } => Some((code.get(), *modifiers)),
            _ => None,
        })
        .ok_or_else(|| "the key was lost".into())
}

#[test]
fn a_letter_given_to_an_action_neither_walks_nor_turns() -> Result {
    for (chord, code, modifiers, rotation) in [
        ("Q", 20, Modifiers::NONE, RotationModifier::Control),
        (
            "CTRL+D",
            7,
            Modifiers::one(Modifier::Control),
            RotationModifier::Control,
        ),
        (
            "SHIFT+S",
            22,
            Modifiers::one(Modifier::Shift),
            RotationModifier::Shift,
        ),
        (
            "ALT+S",
            22,
            Modifiers::one(Modifier::Alt),
            RotationModifier::Alt,
        ),
    ] {
        let mut settings = SettingsState::new(None);
        settings.preferences.controls.movement = MovementKeys::ArrowsAndWasd;
        settings.preferences.controls.rotation = rotation;
        assert_ne!(
            pressed(&mut settings, code, modifiers)?,
            (code, modifiers),
            "{chord} walks or turns until it is given away"
        );
        settings
            .preferences
            .custom_hotkeys
            .insert(chord.into(), say("hi"));
        assert_eq!(
            pressed(&mut settings, code, modifiers)?,
            (code, modifiers),
            "{chord}"
        );
    }
    Ok(())
}

#[test]
fn a_reserved_default_key_goes_back_to_its_own_feature() -> Result {
    let reserved = ["ENTER", "KEYPADENTER", "CTRL+SHIFT+G", "CTRL+SHIFT+L"];
    let mut seen = 0;
    for binding in crate::play::preference_bindings()? {
        if !reserved.contains(&binding.default_chord) {
            continue;
        }
        let mut preferences = ReferencePreferences::default();
        preferences
            .keybindings
            .insert(binding.id.into(), String::new());
        preferences.rebind(binding.id, binding.default_chord)?;
        preferences.validate()?;
        seen += 1;
    }
    assert!(seen > 0);
    Ok(())
}

#[test]
fn tab_belongs_to_the_channels_until_the_player_moves_it() -> Result {
    let mut preferences = ReferencePreferences::default();
    assert_eq!(
        preferences.utility_of_key("TAB", true),
        Some(UtilityAction::NextChannel)
    );
    preferences
        .custom_hotkeys
        .insert("TAB".into(), say("hello"));
    assert_eq!(preferences.utility_of_key("TAB", true), None);
    Ok(())
}

#[test]
fn a_later_slot_warns_about_a_key_of_another_preset_before_taking_it() -> Result {
    let (first, later) = (
        "local-spell-action-bar-spell-1",
        "local-spell-action-bar-spell-20",
    );
    let mut preferences = ReferencePreferences::default();
    preferences.add_hotkey_profile("Hunt")?;
    preferences.rebind(first, "SUPER+SHIFT+J")?;
    preferences.select_hotkey_profile("Default")?;
    assert_eq!(
        preferences.chord_use(later, "SUPER+SHIFT+J"),
        Some(ChordUse::ActionBar)
    );
    preferences.take_chord(later, "SUPER+SHIFT+J")?;
    assert_eq!(preferences.chord_use(later, "SUPER+SHIFT+J"), None);
    preferences.select_hotkey_profile("Hunt")?;
    assert_eq!(
        preferences.keybindings.get(first).map(String::as_str),
        Some("")
    );
    Ok(())
}

/// The game action that a key runs after both translations, chat off.
fn played(settings: &mut SettingsState, code: u16) -> Result<(u16, Modifiers)> {
    let (code, modifiers) = pressed(settings, code, Modifiers::NONE)?;
    let press = NormalizedInputEvent::Key {
        code: KeyCode::new(code)?,
        state: ButtonState::Pressed,
        modifiers,
        repeat: false,
    };
    settings
        .input_in_context(&[NormalizedInputEvent::DeviceLost, press], false)
        .0
        .iter()
        .find_map(|event| match event {
            NormalizedInputEvent::Key {
                code, modifiers, ..
            } => Some((code.get(), *modifiers)),
            _ => None,
        })
        .ok_or_else(|| "the key was lost".into())
}

#[test]
fn an_arrow_given_to_an_action_runs_it_while_the_letters_still_walk() -> Result {
    let guild = (10, Modifiers::one(Modifier::Control));
    for movement in [MovementKeys::Arrows, MovementKeys::ArrowsAndWasd] {
        for secondary in [false, true] {
            let mut settings = SettingsState::new(None);
            settings.preferences.controls.movement = movement;
            settings.apply_chat_preset(false)?;
            assert_eq!(played(&mut settings, 82)?, (82, Modifiers::NONE));
            if secondary {
                settings
                    .preferences
                    .rebind_secondary("0040-guild-open", "ARROWUP")?;
            } else {
                settings.preferences.rebind("0040-guild-open", "ARROWUP")?;
            }
            assert_eq!(
                played(&mut settings, 82)?,
                guild,
                "the arrow opens the guild"
            );
            assert_eq!(
                played(&mut settings, 26)?,
                (82, Modifiers::NONE),
                "W still walks north"
            );
            assert_eq!(played(&mut settings, 81)?, (81, Modifiers::NONE));
        }
    }
    Ok(())
}
