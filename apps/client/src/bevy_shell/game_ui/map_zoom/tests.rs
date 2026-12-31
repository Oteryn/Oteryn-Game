
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use bevy::input::keyboard::Key;

fn scale(client: &Client) -> u16 {
    client
        .app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .ui_scale
}

fn press(client: &mut Client, key: KeyCode, letter: &str) -> TestResult {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(key, Key::Character(letter.into()), state)?;
    }
    Ok(())
}

#[test]
fn control_with_plus_and_minus_zooms_the_map() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            let graphics = &mut owner.settings.preferences.graphics;
            graphics.integer_scaling = true;
            // A map that fills its place has no percentage to begin with.
            graphics.fit_viewport = false;
            Ok(())
        })?;
        assert_eq!(scale(&client), 100);
        press(&mut client, KeyCode::Equal, "=")?;
        assert_eq!(scale(&client), 100, "the key alone zooms");
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
        press(&mut client, KeyCode::Equal, "=")?;
        assert_eq!(scale(&client), 122);
        press(&mut client, KeyCode::Minus, "-")?;
        assert_eq!(scale(&client), 100);
        press(&mut client, KeyCode::Minus, "-")?;
        assert_eq!(scale(&client), 85);
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
        press(&mut client, KeyCode::Minus, "-")?;
        assert_eq!(scale(&client), 85);
        Ok(())
    })
}
