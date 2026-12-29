//! The player opens, uses and leaves a public channel, over the whole client.
use super::super::{Action, Control, Field, commands::Tab};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, player_input::PlayerKey, scenario},
    combat_input::PlayCommand,
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::prelude::*;
use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
use oteryn_session::{
    ChatDisposition, ChatIntent, ChatOutcome, ChatRoom, ChatRoomSet, CommandStatus,
};

const TRADE: ChatRoom = ChatRoom::Advertising;
const ACCEPTED: ChatOutcome = ChatOutcome {
    command_id: 1,
    status: CommandStatus::Accepted,
    disposition: ChatDisposition::Ok,
    wait_seconds: 0,
    result_server_sequence: 1,
};

fn rooms(open: &[ChatRoom]) -> ChatRoomSet {
    let mut rooms = ChatRoomSet::default();
    for room in open {
        rooms.insert(*room);
    }
    rooms
}

fn control(app: &mut App, wanted: fn(&Action) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(&control.action).then_some(entity))
}

fn trade_tab(app: &mut App) -> Option<Entity> {
    control(
        app,
        |action| matches!(action, Action::Tab(Tab::Channel(ChannelTab::Room(room))) if *room == TRADE),
    )
}

/// The next room command the player's click asks for.
fn room_command(client: &mut Client) -> TestResult<ChatIntent> {
    client.command("room", |command| match command {
        PlayCommand::ChatPublic(intent) => Some(intent),
        _ => None,
    })
}

#[test]
fn trade_channel_is_joined_written_to_and_left() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                outbox.bevy_public_rooms_listed(rooms(&[
                    ChatRoom::World,
                    ChatRoom::English,
                    ChatRoom::Help,
                    TRADE,
                ]));
                Ok(())
            })?;
            client.drain();
            client.click("Channels", |app| {
                control(app, |action| matches!(action, Action::Channels))
            })?;
            client.click("the trade row", |app| {
                control(app, |action| {
                    matches!(action, Action::Entry(ChannelEntry::Room(room)) if *room == TRADE)
                })
            })?;
            client.click("Open", |app| {
                control(app, |action| matches!(action, Action::Conversation))
            })?;
            let join = room_command(&mut client)?;
            assert_eq!(join, ChatIntent::OpenRoom(TRADE));
            client.link()?.bevy_chat_result(&join, None, &ACCEPTED);
            bevy_chat_fixture(&client.outbox, rooms(&[TRADE]), Vec::new());
            client.shown("the trade tab", trade_tab)?;
            assert_eq!(
                client.link()?.chat_panel().console.current,
                Some(ChannelTab::Room(TRADE))
            );

            client.click("the message field", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Field)>()
                    .iter(world)
                    .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
            })?;
            for key in [PlayerKey::W, PlayerKey::O, PlayerKey::W, PlayerKey::ENTER] {
                client.player_key(key)?;
            }
            let (line, completion) = client.command("chat", |command| match command {
                PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
                _ => None,
            })?;
            assert_eq!(
                line,
                ChatIntent::Room {
                    room: TRADE,
                    text: "wow".into(),
                }
            );
            client
                .link()?
                .bevy_chat_result(&line, Some(&completion), &ACCEPTED);

            client.click("the close button", |app| {
                control(app, |action| matches!(action, Action::Close))
            })?;
            let leave = room_command(&mut client)?;
            assert_eq!(leave, ChatIntent::CloseRoom(TRADE));
            client.link()?.bevy_chat_result(&leave, None, &ACCEPTED);
            bevy_chat_fixture(&client.outbox, ChatRoomSet::default(), Vec::new());
            client.wait("the trade tab closed", |app| trade_tab(app).is_none())?;
        }
        Ok(())
    })
}
