//! The player's own typing state, from the keys he presses to the commands the server gets.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{Live, batch23_answers::Answered},
};
use bevy::input::{
    ButtonState,
    keyboard::{Key, NativeKeyCode},
};
use oteryn_session::{
    player_typing::{CAPABILITY_PLAYER_TYPING_V1, COMMAND_TYPE_PLAYER_TYPING},
    test_support::wire::{
        DomainSnapshot,
        chat::{self, ChatDisposition, ChatIntent, ChatIntentResult, ChatSpeechMode},
    },
};

/// The one boolean field of command 447.
const TYPING: [u8; 2] = [8, 1];
const STOPPED: [u8; 2] = [8, 0];

fn composer(app: &mut App) -> Option<(Entity, String)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field, &EditableText)>()
        .iter(world)
        .find_map(|(entity, field, text)| {
            (*field == Field::Message).then(|| (entity, text.value().to_string()))
        })
}

fn tap(played: &mut Answered, code: KeyCode, key: Key) -> TestResult {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        played.client.key(code, key.clone(), state)?;
    }
    Ok(())
}

/// Types the letters and waits until the field holds the text.
fn write(played: &mut Answered, letters: &str, whole: &str) -> TestResult {
    for letter in letters.chars() {
        tap(
            played,
            KeyCode::Unidentified(NativeKeyCode::Unidentified),
            Key::Character(letter.to_string().into()),
        )?;
    }
    played.until("the typed text", |app| {
        composer(app).is_some_and(|(_, text)| text == whole)
    })
}

/// Waits for the number of typing commands so far, and compares them all.
fn told(played: &mut Answered, expected: &[[u8; 2]]) -> TestResult {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while played.sent(COMMAND_TYPE_PLAYER_TYPING).len() < expected.len()
        && std::time::Instant::now() < end
    {
        played.client.app.update();
        std::thread::yield_now();
    }
    assert_eq!(played.sent(COMMAND_TYPE_PLAYER_TYPING), expected);
    // OTClient tells the server only; the player reads nothing of it.
    let texts = crate::bevy_shell::game_ui::live_client_tests::batch17_script::visible_texts(
        &mut played.client.app,
    );
    assert!(
        !texts.iter().any(|text| text.contains("Typing")),
        "{texts:?}"
    );
    Ok(())
}

/// Crystal's `playerTyping` is told once when the player starts and once when he stops.
#[test]
fn typing_is_sent_once_at_the_first_letter_and_ended_by_clearing_or_sending() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
            let live = Live::new(
                size,
                &[6, chat::CAPABILITY_CHAT_V1, CAPABILITY_PLAYER_TYPING_V1],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &rooms,
                }],
            )?;
            let accepted = chat::encode_chat_intent_result(&ChatIntentResult {
                disposition: ChatDisposition::Ok,
                wait_seconds: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            // `gameplay_transport/player_typing.rs` of dispatch-social accepts 447 with no
            // payload; `chat_intent.rs` answers a sent line.
            let mut played = live.answered(move |kind, _| match kind {
                COMMAND_TYPE_PLAYER_TYPING => Some(Vec::new()),
                chat::COMMAND_TYPE_CHAT_INTENT => Some(accepted.clone()),
                _ => None,
            });
            played.until("the chat", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
            })?;
            played.client.click("the message field", |app| {
                composer(app).map(|(entity, _)| entity)
            })?;
            let field = composer(&mut played.client.app).map(|(entity, _)| entity);
            played.until("the focus of the message field", |app| {
                field.is_some() && app.world().resource::<InputFocus>().get() == field
            })?;
            told(&mut played, &[])?;

            write(&mut played, "h", "h")?;
            told(&mut played, &[TYPING])?;
            write(&mut played, "ey", "hey")?;
            told(&mut played, &[TYPING])?;
            for _ in 0..3 {
                tap(&mut played, KeyCode::Backspace, Key::Backspace)?;
            }
            told(&mut played, &[TYPING, STOPPED])?;

            write(&mut played, "hi", "hi")?;
            told(&mut played, &[TYPING, STOPPED, TYPING])?;
            tap(&mut played, KeyCode::Enter, Key::Enter)?;
            told(&mut played, &[TYPING, STOPPED, TYPING, STOPPED])?;
            played.until("the answered line", |app| {
                composer(app).is_some_and(|(_, text)| text.is_empty())
            })?;
            told(&mut played, &[TYPING, STOPPED, TYPING, STOPPED])?;
            let line = chat::encode_chat_intent(&ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text: "hi".into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            assert_eq!(played.sent(chat::COMMAND_TYPE_CHAT_INTENT), [line]);
        }
        Ok(())
    })
}
