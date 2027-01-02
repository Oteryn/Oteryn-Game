//! Walking and writing with the chat switched off, over the whole client.
use super::super::{ChatModeButton, Field};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, player_keys::PlayerKey, scenario},
    combat_input::PlayCommand,
    input::StepDir,
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{prelude::*, text::EditableText};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_session::{
    ChatDisposition, ChatIntent, ChatOutcome, ChatRoomSet, ChatSpeechMode, CommandStatus,
};

fn mode(app: &App) -> Option<ComposerMode> {
    let owner = app
        .world()
        .non_send::<crate::bevy_shell::owner::HostOwner>();
    let play = owner.play.as_ref()?;
    Some(play.link.chat_panel().console.mode)
}

fn typed(client: &mut Client) -> TestResult<String> {
    let world = client.app.world_mut();
    let text = world
        .query::<(&Field, &EditableText)>()
        .iter(world)
        .find_map(|(field, text)| (*field == Field::Message).then(|| text.value().to_string()));
    text.ok_or_else(|| "no message field".into())
}

/// Presses W and expects one step north and nothing in the message field.
fn walks_north(client: &mut Client) -> TestResult {
    client.drain();
    client.player_key(PlayerKey::W)?;
    let outbox = client.outbox.clone();
    let step = client.command("step", |command| outbox.fixture_step_command(command))?;
    assert_eq!(step, StepDir::North);
    assert_eq!(typed(client)?, "");
    Ok(())
}

/// Chat off: W walks, `open` turns the chat on, Enter sends the line and the chat stays on until
/// Escape; then W walks again.
fn a_message_while_walking(open: PlayerKey) -> TestResult {
    let mut client = Client::new(SIZES[0], |_, outbox| {
        outbox.bevy_target_walk_selected();
        bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
        Ok(())
    })?;
    client.click("the chat mode button", |app| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<ChatModeButton>>()
            .single(world)
            .ok()
    })?;
    client.wait("the chat off", |app| mode(app) == Some(ComposerMode::Off))?;
    walks_north(&mut client)?;
    client.outbox.bevy_step_moved(100, 99, 7);
    // Ctrl with a walking key turns, as in the reference; it opens no window.
    client.press_chord("CTRL+D")?;
    let turn = client.command("turn", |command| match command {
        PlayCommand::ServerMechanic(turn) if turn.capability == 64 => Some(turn.payload),
        _ => None,
    })?;
    assert_eq!(turn, [26, 2, 8, 2]);
    assert_eq!(typed(&mut client)?, "");

    client.drain();
    client.player_key(open)?;
    client.wait("the chat on", |app| mode(app) == Some(ComposerMode::On))?;
    for key in [PlayerKey::W, PlayerKey::O, PlayerKey::W] {
        client.player_key(key)?;
    }
    client.player_key(PlayerKey::ENTER)?;
    let outbox = client.outbox.clone();
    let mut steps = 0;
    let (intent, completion) = client.command("chat", |command| match command {
        PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
        command => {
            steps += usize::from(outbox.fixture_step_command(command).is_some());
            None
        }
    })?;
    assert_eq!(
        intent,
        ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: "wow".into(),
        }
    );
    assert_eq!(steps, 0, "typing walked");
    client.link()?.bevy_chat_result(
        &intent,
        Some(&completion),
        &ChatOutcome {
            command_id: 1,
            status: CommandStatus::Accepted,
            disposition: ChatDisposition::Ok,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );
    for _ in 0..3 {
        client.app.update();
    }
    assert_eq!(mode(&client.app), Some(ComposerMode::On));
    client.player_key(PlayerKey::ESCAPE)?;
    client.wait("chat off again", |app| mode(app) == Some(ComposerMode::Off))?;
    walks_north(&mut client)
}

#[test]
fn keypad_enter_opens_the_chat_and_escape_returns_to_walking() -> TestResult {
    scenario(|| a_message_while_walking(PlayerKey::KEYPAD_ENTER))
}

/// The reference opens the switched-off chat with Enter.
#[test]
fn enter_opens_the_chat_and_escape_returns_to_walking() -> TestResult {
    scenario(|| a_message_while_walking(PlayerKey::ENTER))
}
