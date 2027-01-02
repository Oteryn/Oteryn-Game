//! A player reported from the menu of a chat line, with the mouse and the keyboard.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::text::TextReadWriteMode;
use oteryn_session::{ActorPosition, ChatLine, ChatRoomSet, ChatSpeaker, ChatSpeechMode};

const INSULT: &str = "Give me your gold.";
/// "Advertising in name" of the reasons that Canary numbers from zero.
const REASON: u8 = 2;
/// "Statement" of the report types that Canary numbers from zero.
const STATEMENT: u8 = 1;

fn control(app: &mut App, wanted: fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(control.kind).then_some(entity))
}

fn says(app: &mut App, words: &str) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<&Text, With<Status>>()
        .iter(world)
        .any(|text| text.0.contains(words))
}

fn comment(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == 4).then_some(entity))
}

#[test]
fn a_report_from_the_chat_menu_names_the_speaker_and_the_chosen_reason() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                bevy_chat_fixture(
                    outbox,
                    ChatRoomSet::default(),
                    vec![ChatLine::Local {
                        speaker: ChatSpeaker {
                            identity: [1; 16],
                            generation: std::num::NonZeroU64::MIN,
                        },
                        speaker_name: "Bandit".into(),
                        mode: ChatSpeechMode::Say,
                        text: INSULT.into(),
                        position: ActorPosition {
                            x: 101,
                            y: 100,
                            floor: 7,
                        },
                    }],
                );
                outbox.bevy_report_selected(true);
                Ok(())
            })?;
            client.player_right_click("the chat line", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &EditableText, &TextReadWriteMode)>()
                    .iter(world)
                    .find_map(|(entity, row, mode)| {
                        (*mode == TextReadWriteMode::ReadOnly
                            && row.value().to_string().contains(INSULT))
                        .then_some(entity)
                    })
            })?;
            client.choose("Report Bandit")?;
            // The line goes with the report, and the window says what is still missing.
            client.wait("the quoted line", |app| {
                let quoted = comment(app).and_then(|field| {
                    let text = app.world().get::<EditableText>(field)?;
                    Some(text.value().to_string())
                });
                quoted.as_deref() == Some("\"Give me your gold.\" ")
            })?;
            assert_eq!(client.link()?.player_report_panel().fields[1], "1");
            client.wait("the missing reason", |app| {
                says(app, "You must select a reason.")
            })?;
            client.click("the reason", |app| {
                control(app, |kind| matches!(kind, Kind::Reason(REASON)))
            })?;
            client.wait("no missing part", |app| !says(app, "You must"))?;
            client.click("the report type", |app| {
                control(app, |kind| matches!(kind, Kind::Action(STATEMENT)))
            })?;
            client.option_type("the comment", comment, "said it twice")?;
            client.drain();
            client.click("Send", |app| {
                control(app, |kind| matches!(kind, Kind::Send))
            })?;
            let report = client.command("rule violation", |command| match command {
                PlayCommand::Feature(command)
                    if command.kind == wire::COMMAND_TYPE_PLAYER_REPORT =>
                {
                    Some(wire::decode_player_report_request(&command.payload))
                }
                _ => None,
            })?;
            let report = report.map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                (report.kind, report.reason, report.action),
                (wire::KIND_RULE_VIOLATION, REASON, STATEMENT)
            );
            assert_eq!(report.target, "Bandit");
            assert_eq!(report.comment, "said it twice");
        }
        Ok(())
    })
}
