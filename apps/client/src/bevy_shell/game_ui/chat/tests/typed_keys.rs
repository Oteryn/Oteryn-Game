//! Typing into the focused chat input of the whole client: letters are text, a spell key casts.
//! The window backend's key event cannot be built in a test, so each key is given to the text
//! field and to the game's keyboard route in the forms these receive from it.
use super::super::Field;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        input::{ChatComposer, route_keyboard},
        owner::HostOwner,
    },
    combat_input::{CombatCommand, PlayCommand},
    input::StepDir,
    play::{MovementKeys, feature_0007_chat::protocol::bevy_chat_fixture},
};
use bevy::{
    input::keyboard::{Key, KeyboardInput},
    input_focus::InputFocus,
    prelude::*,
    text::EditableText,
    window::PrimaryWindow,
};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_input_actions::{ButtonState, Modifiers, NormalizedInputEvent};
use oteryn_session::ChatRoomSet;

/// A key: its USB code, Bevy's code and the letter it types.
type TypedKey = (u16, KeyCode, Option<&'static str>);

const W: TypedKey = (26, KeyCode::KeyW, Some("w"));
const A: TypedKey = (4, KeyCode::KeyA, Some("a"));
const S: TypedKey = (22, KeyCode::KeyS, Some("s"));
const D: TypedKey = (7, KeyCode::KeyD, Some("d"));
const F1: TypedKey = (58, KeyCode::F1, None);

/// Presses and releases one key, then runs a frame.
fn strike(client: &mut Client, (code, key_code, letter): TypedKey) -> TestResult {
    let world = client.app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)?;
    // The game's route asks which editor has the focus, as `input::route` does.
    let editor = world
        .resource::<InputFocus>()
        .get()
        .filter(|entity| world.get::<EditableText>(*entity).is_some())
        .map(|entity| world.get::<ChatComposer>(entity).is_some());
    for pressed in [true, false] {
        world.write_message(KeyboardInput {
            key_code,
            logical_key: letter.map_or(Key::F1, |letter| Key::Character(letter.into())),
            state: if pressed {
                bevy::input::ButtonState::Pressed
            } else {
                bevy::input::ButtonState::Released
            },
            text: letter.filter(|_| pressed).map(Into::into),
            repeat: false,
            window,
        });
        let event = NormalizedInputEvent::Key {
            code: oteryn_input_actions::KeyCode::new(code)?,
            state: if pressed {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            },
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        route_keyboard(&mut world.non_send_mut::<HostOwner>(), event, false, editor);
    }
    client.app.update();
    Ok(())
}

/// The message field; the closed recipient dialog has a chat field of its own.
fn composer(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
}

fn typed(app: &mut App) -> Option<String> {
    let composer = composer(app)?;
    let editor = app.world().get::<EditableText>(composer)?;
    Some(editor.value().to_string())
}

#[test]
fn wasd_in_the_chat_input_is_text_and_f1_still_casts() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                owner.settings.preferences.controls.movement = MovementKeys::ArrowsAndWasd;
                Ok(())
            })?;
            // Chat Auto: the keys walk until the player clicks into the input.
            client.link()?.chat_set_mode(ComposerMode::Auto);
            client.app.update();
            let outbox = client.outbox.clone();
            strike(&mut client, W)?;
            let step = client.command("step", |command| outbox.fixture_step_command(command))?;
            assert_eq!(step, StepDir::North, "the same key walks without the chat");
            client.outbox.bevy_step_moved(100, 99, 7);
            for _ in 0..3 {
                client.app.update();
            }
            client.drain();

            client.click("the chat input", composer)?;
            let input = composer(&mut client.app);
            client.wait("the chat input to take the focus", |app| {
                input.is_some() && app.world().resource::<InputFocus>().get() == input
            })?;
            for key in [W, A, S, D] {
                strike(&mut client, key)?;
            }
            client.wait("the typed word in the chat input", |app| {
                typed(app).as_deref() == Some("wasd")
            })?;
            {
                // The first slot answers to F1 without any key setup, also while the chat is on.
                let link = client.link()?;
                assert!(link.spell_bar_bind(&["71", "", "", ""].map(str::to_owned)));
            }
            strike(&mut client, F1)?;
            let mut stepped = false;
            let cast = client.command("spell", |command| match command {
                PlayCommand::Combat(CombatCommand::Cast(spell)) => Some(spell.get()),
                command => {
                    stepped |= outbox.fixture_step_command(command).is_some();
                    None
                }
            })?;
            assert_eq!(cast, 71);
            assert!(!stepped, "typing walked");
            assert_eq!(typed(&mut client.app).as_deref(), Some("wasd"));
        }
        Ok(())
    })
}
