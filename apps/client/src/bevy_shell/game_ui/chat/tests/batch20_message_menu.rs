//! The menu of a chat line under the right mouse button, in the whole client.
use super::super::widgets::CopyText;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::clipboard_writer::ClipboardWriter,
    },
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{
    prelude::*,
    text::{EditableText, TextReadWriteMode},
};
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::{ActorPosition, ChatLine, ChatRoomSet, ChatSpeaker, ChatSpeechMode};

const FIRST: &str = "Mind the stairs.";
const SECOND: &str = "The shop is closed.";

/// What the menu copied; the clipboard of the system belongs to every program of the machine.
#[derive(Resource, Default)]
struct Copied(String);

fn say(name: &str, text: &str) -> ChatLine {
    ChatLine::Local {
        speaker: ChatSpeaker {
            identity: [1; 16],
            generation: std::num::NonZeroU64::MIN,
        },
        speaker_name: name.into(),
        mode: ChatSpeechMode::Say,
        text: text.into(),
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
    }
}

/// Two players spoke near the player.
fn heard(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        bevy_chat_fixture(
            outbox,
            ChatRoomSet::default(),
            vec![say("Ally", FIRST), say("Baker", SECOND)],
        );
        Ok(())
    })?;
    let world = client.app.world_mut();
    world.remove_resource::<ClipboardWriter>();
    world.init_resource::<Copied>();
    world.add_observer(|copy: On<CopyText>, mut copied: ResMut<Copied>| {
        copied.0.clone_from(&copy.0);
    });
    Ok(client)
}

/// The row of the console that shows this text.
fn line(app: &mut App, text: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &EditableText, &TextReadWriteMode)>()
        .iter(world)
        .find_map(|(entity, row, mode)| {
            (*mode == TextReadWriteMode::ReadOnly && row.value().to_string().contains(text))
                .then_some(entity)
        })
}

fn pick(client: &mut Client, text: &str, entry: &str) -> TestResult {
    client.player_right_click(text, |app| line(app, text))?;
    client.choose(entry)
}

#[test]
fn copy_message_takes_the_clicked_line_and_copy_name_its_speaker() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = heard(size)?;
            for (speaker, text) in [("Ally", FIRST), ("Baker", SECOND)] {
                pick(&mut client, text, "Copy Message")?;
                let row = line(&mut client.app, text).ok_or("the line vanished")?;
                let shown = client
                    .app
                    .world()
                    .get::<EditableText>(row)
                    .ok_or("the text of the line")?
                    .value()
                    .to_string();
                assert!(shown.contains(speaker), "{shown:?} names no {speaker}");
                // The log keeps the end of the line for a copy of several lines.
                let copied = client.app.world().resource::<Copied>().0.clone();
                assert_eq!(copied.trim_end_matches('\n'), shown);

                pick(&mut client, text, "Copy Name")?;
                assert_eq!(client.app.world().resource::<Copied>().0, speaker);
            }
        }
        Ok(())
    })
}

#[test]
fn select_all_selects_every_line_of_the_console() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[0])?;
        pick(&mut client, SECOND, "Select All")?;
        client.wait("both lines selected", |app| {
            let world = app.world_mut();
            world
                .query::<(&EditableText, &TextReadWriteMode)>()
                .iter(world)
                .filter(|(_, mode)| **mode == TextReadWriteMode::ReadOnly)
                .filter_map(|(row, _)| row.editor().selected_text())
                .any(|selected| selected.contains(FIRST) && selected.contains(SECOND))
        })
    })
}

#[test]
fn message_to_and_ignore_act_on_the_speaker_of_the_clicked_line() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[0])?;
        pick(&mut client, SECOND, "Ignore Baker")?;
        let ignored = client.link()?.chat_panel().console.communication.ignored;
        assert!(ignored.contains("Baker") && !ignored.contains("Ally"));

        pick(&mut client, FIRST, "Message to Ally")?;
        assert_eq!(
            client.link()?.chat_panel().console.current,
            Some(ChannelTab::Conversation("Ally".into()))
        );
        Ok(())
    })
}
