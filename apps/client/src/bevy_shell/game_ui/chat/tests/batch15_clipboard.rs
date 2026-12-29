//! Selecting, copying and pasting with the keyboard in the chat input of the whole client.
//! The clipboard of the operating system belongs to every program of the machine and is
//! missing on a server without a screen, so here the test holds the copied text.
use super::super::Field;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        input::{ChatComposer, route_keyboard},
        owner::HostOwner,
    },
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{
    input::keyboard::{Key, KeyboardInput},
    input_focus::InputFocus,
    prelude::*,
    text::{EditableText, EditableTextSystems, TextEdit},
    window::PrimaryWindow,
};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_input_actions::{ButtonState, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::ChatRoomSet;

/// The text that the chat input copied.
#[derive(Resource, Default)]
struct Copied(String);

/// Takes the place of the operating system's clipboard for the edits that the keys queued.
fn clipboard(
    mut copied: ResMut<Copied>,
    mut composers: Query<&mut EditableText, With<ChatComposer>>,
) {
    for mut field in &mut composers {
        if !field
            .pending_edits
            .iter()
            .any(|edit| matches!(edit, TextEdit::Copy | TextEdit::Paste))
        {
            continue;
        }
        let selected = field
            .editor()
            .selected_text()
            .unwrap_or_default()
            .to_owned();
        for edit in std::mem::take(&mut field.pending_edits) {
            match edit {
                TextEdit::Copy => copied.0.clone_from(&selected),
                TextEdit::Paste => {
                    let text = copied.0.as_str().into();
                    field.pending_edits.push(TextEdit::Insert(text));
                }
                other => field.pending_edits.push(other),
            }
        }
    }
}

/// A key: its USB code, Bevy's code and what it means to the text field.
struct Press(u16, KeyCode, Key);

fn letter(code: u16, key_code: KeyCode, letter: &str) -> Press {
    Press(code, key_code, Key::Character(letter.into()))
}

/// One key change for the text field and for the game's keyboard route, then one frame.
fn change(
    client: &mut Client,
    Press(code, key_code, logical_key): &Press,
    modifiers: Modifiers,
    pressed: bool,
) -> TestResult {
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
    let text = match logical_key {
        Key::Character(text) if pressed => Some(text.clone()),
        _ => None,
    };
    world.write_message(KeyboardInput {
        key_code: *key_code,
        logical_key: logical_key.clone(),
        state: if pressed {
            bevy::input::ButtonState::Pressed
        } else {
            bevy::input::ButtonState::Released
        },
        text,
        repeat: false,
        window,
    });
    let event = NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(*code)?,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
        modifiers,
        repeat: false,
    };
    route_keyboard(&mut world.non_send_mut::<HostOwner>(), event, false, editor);
    client.app.update();
    Ok(())
}

fn strike(client: &mut Client, key: &Press, modifiers: Modifiers) -> TestResult {
    change(client, key, modifiers, true)?;
    change(client, key, modifiers, false)
}

/// Strikes the key while the player holds the other one.
fn with_held(client: &mut Client, held: (&Press, Modifier), key: &Press) -> TestResult {
    let (held, modifier) = held;
    change(client, held, Modifiers::one(modifier), true)?;
    strike(client, key, Modifiers::one(modifier))?;
    change(client, held, Modifiers::NONE, false)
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

fn selected(app: &mut App) -> Option<String> {
    let composer = composer(app)?;
    let editor = app.world().get::<EditableText>(composer)?;
    editor.editor().selected_text().map(str::to_owned)
}

#[test]
fn chat_text_is_selected_copied_and_pasted_with_the_keyboard() -> TestResult {
    scenario(|| {
        let control = Press(224, KeyCode::ControlLeft, Key::Control);
        let control = (&control, Modifier::Control);
        let shift = Press(225, KeyCode::ShiftLeft, Key::Shift);
        let shift = (&shift, Modifier::Shift);
        let home = Press(74, KeyCode::Home, Key::Home);
        let end = Press(77, KeyCode::End, Key::End);
        let c = letter(6, KeyCode::KeyC, "c");
        let v = letter(25, KeyCode::KeyV, "v");
        let word = [
            letter(11, KeyCode::KeyH, "h"),
            letter(8, KeyCode::KeyE, "e"),
            letter(15, KeyCode::KeyL, "l"),
            letter(15, KeyCode::KeyL, "l"),
        ];
        let s = letter(22, KeyCode::KeyS, "s");
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                Ok(())
            })?;
            client
                .app
                .init_resource::<Copied>()
                .add_systems(PostUpdate, clipboard.before(EditableTextSystems));
            client.link()?.chat_set_mode(ComposerMode::Auto);
            client.click("the chat input", composer)?;
            let input = composer(&mut client.app);
            client.wait("the chat input to take the focus", |app| {
                input.is_some() && app.world().resource::<InputFocus>().get() == input
            })?;
            for key in &word {
                strike(&mut client, key, Modifiers::NONE)?;
            }
            client.wait("the typed word", |app| {
                typed(app).as_deref() == Some("hell")
            })?;
            assert!(!client.link()?.vip_is_open());

            strike(&mut client, &home, Modifiers::NONE)?;
            with_held(&mut client, shift, &end)?;
            client.wait("the whole word selected", |app| {
                selected(app).as_deref() == Some("hell")
            })?;
            with_held(&mut client, control, &c)?;
            assert_eq!(client.app.world().resource::<Copied>().0, "hell");
            assert_eq!(typed(&mut client.app).as_deref(), Some("hell"));

            // The first paste replaces the selection, the second one goes behind it.
            with_held(&mut client, control, &v)?;
            assert_eq!(typed(&mut client.app).as_deref(), Some("hell"));
            with_held(&mut client, control, &v)?;
            client.wait("the word twice", |app| {
                typed(app).as_deref() == Some("hellhell")
            })?;
            assert!(
                !client.link()?.vip_is_open(),
                "Ctrl+V in the chat input opened the VIP window"
            );

            strike(&mut client, &home, Modifiers::NONE)?;
            strike(&mut client, &s, Modifiers::NONE)?;
            client.wait("a letter at the start", |app| {
                typed(app).as_deref() == Some("shellhell")
            })?;
        }
        Ok(())
    })
}
