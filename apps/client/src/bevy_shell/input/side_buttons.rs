//! The side buttons of the mouse as hotkeys (`logics/const.lua` of OTClient's action bar names them
//! "Mouse4" and "Mouse5"). The game gets them as two key codes no keyboard has, and the windows
//! that wait for a key get them as the unused keys F34 and F35.
use bevy::{
    input::{
        keyboard::{Key, KeyboardInput},
        mouse::MouseButtonInput,
    },
    prelude::*,
};
use oteryn_client_ui::registered_key::{MOUSE_BACK, MOUSE_FORWARD};
use oteryn_input_actions::NormalizedInputEvent;

/// A press of a side button as the press of its key; every other event as it is.
pub(in crate::bevy_shell) fn as_key(event: NormalizedInputEvent) -> NormalizedInputEvent {
    let NormalizedInputEvent::MouseButton {
        button,
        state,
        modifiers,
    } = event
    else {
        return event;
    };
    let code = match button.get() {
        4 => MOUSE_BACK,
        5 => MOUSE_FORWARD,
        _ => return event,
    };
    oteryn_input_actions::KeyCode::new(code).map_or(event, |code| NormalizedInputEvent::Key {
        code,
        modifiers,
        state,
        repeat: false,
    })
}

/// The name a chord gives this key: `MOUSE4` and `MOUSE5` for the side buttons.
pub(in crate::bevy_shell) fn key_name(key: KeyCode) -> String {
    match key {
        KeyCode::F34 => "MOUSE4".into(),
        KeyCode::F35 => "MOUSE5".into(),
        key => format!("{key:?}").to_ascii_uppercase(),
    }
}

/// Runs before Bevy reads the keyboard, so the key is held as long as the button is.
pub(in crate::bevy_shell) fn press_keys(
    mut buttons: MessageReader<MouseButtonInput>,
    mut keys: MessageWriter<KeyboardInput>,
) {
    for button in buttons.read() {
        let (key_code, logical_key) = match button.button {
            MouseButton::Back => (KeyCode::F34, Key::F34),
            MouseButton::Forward => (KeyCode::F35, Key::F35),
            _ => continue,
        };
        keys.write(KeyboardInput {
            key_code,
            logical_key,
            state: button.state,
            text: None,
            repeat: false,
            window: button.window,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::input::{ButtonState, InputPlugin};
    use oteryn_input_actions::{ButtonState as Physical, Modifier, Modifiers};

    #[test]
    fn a_side_button_is_the_key_of_its_chord() -> Result<(), Box<dyn std::error::Error>> {
        for (button, chord) in [(4, "CTRL+MOUSE4"), (5, "CTRL+MOUSE5")] {
            let event = as_key(NormalizedInputEvent::MouseButton {
                button: oteryn_input_actions::MouseButton::new(button)?,
                state: Physical::Pressed,
                modifiers: Modifiers::one(Modifier::Control),
            });
            let NormalizedInputEvent::Key {
                code, modifiers, ..
            } = event
            else {
                return Err("still a mouse button".into());
            };
            assert_eq!(
                oteryn_client_ui::registered_key::parse(chord),
                Some((code, modifiers))
            );
        }
        let left = NormalizedInputEvent::MouseButton {
            button: oteryn_input_actions::MouseButton::PRIMARY,
            state: Physical::Pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(as_key(left.clone()), left);
        Ok(())
    }

    #[test]
    fn a_window_that_waits_for_a_key_reads_the_side_button() {
        let mut app = App::new();
        app.add_plugins(InputPlugin)
            .add_systems(PreUpdate, press_keys.before(bevy::input::InputSystems));
        let window = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(MouseButtonInput {
            button: MouseButton::Forward,
            state: ButtonState::Pressed,
            window,
        });
        app.update();
        let held = app.world().resource::<ButtonInput<KeyCode>>();
        assert!(held.just_pressed(KeyCode::F35));
        assert_eq!(key_name(KeyCode::F35), "MOUSE5");
    }
}
