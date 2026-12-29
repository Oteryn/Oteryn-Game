//! The question before a link of a chat line reaches the clipboard, with its option on and off.
use super::super::widgets::CopyText;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
        game_ui::clipboard_writer::ClipboardWriter,
    },
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{
    prelude::*,
    text::{EditableText, TextReadWriteMode},
};
use oteryn_session::{ActorPosition, ChatLine, ChatRoomSet, ChatSpeaker, ChatSpeechMode};

const PLAIN: &str = "Mind the stairs.";
const LINK: &str = "Read https://example.org/stairs first.";
const QUESTION: &str = "Copy link to clipboard";

/// What went to the clipboard; the system's own belongs to every program of the machine.
#[derive(Resource, Default)]
struct Copied(Vec<String>);

fn say(text: &str) -> ChatLine {
    ChatLine::Local {
        speaker: ChatSpeaker {
            identity: [1; 16],
            generation: std::num::NonZeroU64::MIN,
        },
        speaker_name: "Ally".into(),
        mode: ChatSpeechMode::Say,
        text: text.into(),
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
    }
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

/// Copies the line by its menu under the right button.
fn copy(client: &mut Client, text: &str) -> TestResult {
    client.player_right_click(text, |app| line(app, text))?;
    client.choose("Copy Message")
}

fn asked(client: &mut Client) -> TestResult {
    client.wait("the question about the link", |app| {
        button_captioned(app, QUESTION).is_some()
    })
}

fn copied(client: &mut Client) -> Vec<String> {
    std::mem::take(&mut client.app.world_mut().resource_mut::<Copied>().0)
}

/// Waits for the one copy, which holds this text.
fn holds(client: &mut Client, text: &str) -> TestResult {
    client.wait("the copied line", |app| {
        !app.world().resource::<Copied>().0.is_empty()
    })?;
    let copies = copied(client);
    assert!(
        copies.len() == 1 && copies[0].contains(text),
        "{copies:?} instead of {text:?}"
    );
    Ok(())
}

#[test]
fn a_chat_link_reaches_the_clipboard_after_the_answer_or_with_the_question_off() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), vec![say(PLAIN), say(LINK)]);
                Ok(())
            })?;
            let world = client.app.world_mut();
            world.remove_resource::<ClipboardWriter>();
            world.init_resource::<Copied>();
            world.add_observer(|copy: On<CopyText>, mut copied: ResMut<Copied>| {
                copied.0.push(copy.0.clone());
            });

            // A new player is asked, and only about a line with a link.
            copy(&mut client, PLAIN)?;
            holds(&mut client, PLAIN)?;
            copy(&mut client, LINK)?;
            asked(&mut client)?;
            assert!(copied(&mut client).is_empty(), "copied before the answer");
            client.choose("Cancel")?;
            client.wait("the question closed", |app| {
                button_captioned(app, QUESTION).is_none()
            })?;
            assert!(copied(&mut client).is_empty(), "copied after Cancel");
            copy(&mut client, LINK)?;
            asked(&mut client)?;
            assert!(copied(&mut client).is_empty(), "copied before the answer");
            client.choose(QUESTION)?;
            holds(&mut client, LINK)?;

            // Without the option the same choice copies at once.
            client.open_options(&[
                "options.advanced",
                "options.page.Interface",
                "interface.confirm_copy_link",
            ])?;
            client.close_options()?;
            copy(&mut client, LINK)?;
            holds(&mut client, LINK)?;
            assert!(button_captioned(&mut client.app, QUESTION).is_none());
        }
        Ok(())
    })
}
