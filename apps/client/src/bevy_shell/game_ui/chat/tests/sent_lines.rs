//! OTClient's `sendCurrentMessage` and `messageHistory` in the whole client.
use super::super::Field;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, player_keys::PlayerKey, scenario},
    combat_input::{ChatCompletion, PlayCommand},
    play::{SettingsState, feature_0007_chat::protocol::bevy_chat_fixture},
};
use bevy::{
    app::AppExit,
    input::{ButtonState, keyboard::Key},
    prelude::*,
    text::EditableText,
};
use oteryn_session::{ChatDisposition, ChatIntent, ChatOutcome, ChatRoomSet, CommandStatus};

fn written(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&Field, &EditableText)>()
        .iter(world)
        .find_map(|(field, text)| (*field == Field::Message).then(|| text.value().to_string()))
}

fn client(size: [u32; 2], settings: &std::path::Path) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, outbox| {
        owner.settings = SettingsState::new(Some(settings.to_owned()));
        bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
        Ok(())
    })?;
    client.wait("the message field", |app| written(app).is_some())?;
    client.drain();
    Ok(client)
}

fn said(client: &mut Client) -> TestResult<(ChatIntent, ChatCompletion)> {
    client.command("chat", |command| match command {
        PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
        _ => None,
    })
}

/// Types the letter, sends it, and expects an empty field in the same moment.
fn say(
    client: &mut Client,
    key: PlayerKey,
    text: &str,
) -> TestResult<(ChatIntent, ChatCompletion)> {
    client.player_key(key)?;
    client.player_key(PlayerKey::ENTER)?;
    let sent = said(client)?;
    assert!(matches!(&sent.0, ChatIntent::Say { text: line, .. } if line == text));
    assert_eq!(written(&mut client.app).as_deref(), Some(""));
    Ok(sent)
}

fn older(client: &mut Client) -> TestResult<Option<String>> {
    client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(KeyCode::ArrowUp, Key::ArrowUp, state)?;
    }
    client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Released)?;
    Ok(written(&mut client.app))
}

#[test]
fn two_quick_lines_are_both_sent_and_kept_for_the_next_start() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let folder = tempfile::tempdir()?;
            let settings = folder.path().join("settings.json");
            let mut first = client(size, &settings)?;
            // The server has answered neither line when the next key is pressed.
            say(&mut first, PlayerKey::W, "w")?;
            say(&mut first, PlayerKey::O, "o")?;
            // With Ctrl or Super the key is a hotkey of the player, not the history.
            for (code, key) in [
                (KeyCode::ControlLeft, Key::Control),
                (KeyCode::SuperLeft, Key::Super),
            ] {
                first.key(code, key.clone(), ButtonState::Pressed)?;
                assert_eq!(older(&mut first)?.as_deref(), Some(""));
                first.key(code, key, ButtonState::Released)?;
            }
            assert_eq!(older(&mut first)?.as_deref(), Some("o"));
            assert_eq!(older(&mut first)?.as_deref(), Some("w"));
            first.app.world_mut().write_message(AppExit::Success);
            first.app.update();
            drop(first);

            let mut second = client(size, &settings)?;
            assert_eq!(older(&mut second)?.as_deref(), Some("o"));
            assert_eq!(older(&mut second)?.as_deref(), Some("w"));
        }
        Ok(())
    })
}

#[test]
fn a_refused_line_returns_only_to_an_empty_field() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let mut client = client(SIZES[0], &folder.path().join("settings.json"))?;
        let refuse = |client: &mut Client, sent: &(ChatIntent, ChatCompletion)| -> TestResult {
            client.link()?.bevy_chat_result(
                &sent.0,
                Some(&sent.1),
                &ChatOutcome {
                    command_id: 1,
                    status: CommandStatus::Accepted,
                    disposition: ChatDisposition::Rejected,
                    wait_seconds: 0,
                    result_server_sequence: 1,
                },
            );
            client.app.update();
            client.app.update();
            Ok(())
        };
        let sent = say(&mut client, PlayerKey::W, "w")?;
        client.player_key(PlayerKey::O)?;
        refuse(&mut client, &sent)?;
        assert_eq!(written(&mut client.app).as_deref(), Some("o"));

        client.player_key(PlayerKey::ENTER)?;
        let sent = said(&mut client)?;
        refuse(&mut client, &sent)?;
        assert_eq!(written(&mut client.app).as_deref(), Some("o"));
        Ok(())
    })
}

#[test]
fn the_history_keeps_five_hundred_lines() {
    let mut history = super::super::history::SentHistory::default();
    for line in 0..600 {
        history.sent(line.to_string());
        history.sent(line.to_string());
    }
    assert_eq!(history.lines.len(), 500);
    assert_eq!(history.lines.front().map(String::as_str), Some("100"));
}
