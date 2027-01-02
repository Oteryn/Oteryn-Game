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
    input::{ButtonState, keyboard::Key},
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

/// The marked text of each line, from the top.
fn marks(app: &App) -> Vec<Option<String>> {
    let world = app.world();
    world
        .resource::<super::super::ChatState>()
        .row_entities
        .iter()
        .filter_map(|row| world.get::<EditableText>(*row))
        .map(|row| row.editor().selected_text().map(str::to_owned))
        .filter(|mark| mark.as_deref() != Some(""))
        .collect()
}

/// Ctrl+C as the text field and the game see it.
fn copy_marked(client: &mut Client) -> TestResult<String> {
    client.app.world_mut().resource_mut::<Copied>().0.clear();
    let c = || Key::Character("c".into());
    client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
    client.key(KeyCode::KeyC, c(), ButtonState::Pressed)?;
    client.key(KeyCode::KeyC, c(), ButtonState::Released)?;
    client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
    client.wait("the copied text", |app| {
        !app.world().resource::<Copied>().0.is_empty()
    })?;
    Ok(client.app.world().resource::<Copied>().0.clone())
}

/// OTClient's `selectAll`, and `Ctrl+C` while the message field has the keyboard.
#[test]
fn select_all_marks_every_line_and_ctrl_c_copies_them() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[0])?;
        pick(&mut client, SECOND, "Select All")?;
        client.wait("both lines marked", |app| {
            marks(app).iter().filter(|mark| mark.is_some()).count() >= 2
        })?;
        let copied = copy_marked(&mut client)?;
        assert!(copied.contains(FIRST) && copied.contains(SECOND));
        assert!(copied.contains('\n'));

        // The menu's Copy takes the same lines, whichever of them was clicked.
        client.app.world_mut().resource_mut::<Copied>().0.clear();
        pick(&mut client, SECOND, "Copy")?;
        client.wait("the lines copied by the menu", |app| {
            app.world().resource::<Copied>().0 == copied
        })?;
        Ok(())
    })
}

/// A drag from one line to the next marks both, a new line leaves the mark, a press ends it.
#[test]
fn a_drag_marks_text_over_two_lines() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = heard(size)?;
            let (_, from) = client.shown("the first line", |app| line(app, FIRST))?;
            let (_, to) = client.shown("the second line", |app| line(app, SECOND))?;
            let inside = |row: Rect| Vec2::new(row.min.x + 60., row.center().y).round();
            client.point_at(inside(from))?;
            client.hold(ButtonState::Pressed)?;
            client.point_at(inside(from).lerp(inside(to), 0.5))?;
            client.point_at(inside(to))?;
            client.hold(ButtonState::Released)?;
            let marked = |app: &App| marks(app).into_iter().flatten().collect::<Vec<_>>();
            client.wait("text marked in two lines", |app| marked(app).len() == 2)?;
            let before = marked(&client.app);
            let first = line(&mut client.app, FIRST).ok_or("the first line")?;
            let whole = client
                .app
                .world()
                .get::<EditableText>(first)
                .ok_or("its text")?
                .value()
                .to_string();
            assert!(whole.ends_with(&before[0]), "{before:?}");
            assert_eq!(copy_marked(&mut client)?, before.join("\n"));

            bevy_chat_fixture(
                &client.outbox,
                ChatRoomSet::default(),
                vec![
                    say("Ally", FIRST),
                    say("Baker", SECOND),
                    say("Ally", "New."),
                ],
            );
            client.wait("the new line", |app| line(app, "New.").is_some())?;
            assert_eq!(marked(&client.app), before);

            client.click("the second line", |app| line(app, SECOND))?;
            client.wait("the mark gone", |app| marked(app).is_empty())?;
        }
        Ok(())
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
