//! Walking and writing with the chat switched off, over the whole client.
use super::super::{ChatModeButton, Field};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, player_input::PlayerKey, scenario},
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

/// Chat off: W walks, `open` starts one message, Enter sends it and W walks again.
fn one_message_while_walking(open: PlayerKey) -> TestResult {
    let mut client = Client::new(SIZES[0], |owner, outbox| {
        owner.settings.preferences.controls.movement = crate::play::MovementKeys::ArrowsAndWasd;
        bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
        Ok(())
    })?;
    for expected in [ComposerMode::Auto, ComposerMode::Off] {
        client.click("the chat mode button", |app| {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<ChatModeButton>>()
                .single(world)
                .ok()
        })?;
        client.wait("the next chat mode", |app| mode(app) == Some(expected))?;
    }
    walks_north(&mut client)?;
    client.outbox.bevy_step_moved(100, 99, 7);

    client.drain();
    client.player_key(open)?;
    client.wait("the temporary chat", |app| {
        mode(app) == Some(ComposerMode::Temporary)
    })?;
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
    client.wait("chat off again", |app| mode(app) == Some(ComposerMode::Off))?;
    walks_north(&mut client)
}

#[test]
fn keypad_enter_writes_one_message_and_returns_to_walking() -> TestResult {
    scenario(|| one_message_while_walking(PlayerKey::KEYPAD_ENTER))
}

/// The reference opens the switched-off chat with Enter.
#[test]
fn enter_writes_one_message_and_returns_to_walking() -> TestResult {
    scenario(|| one_message_while_walking(PlayerKey::ENTER))
}
