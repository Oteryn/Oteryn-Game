//! The leader sets the guild's message of the day from the chat line, over a real session.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
use oteryn_session::{
    guild::{self, GuildIntentResult, GuildQuery, GuildQueryResult, GuildSummary},
    test_support::wire::{
        DomainSnapshot,
        chat::{self, guild_room},
    },
};

const GUILD: [u8; 16] = [2, 2, 2, 2, 2, 2, 0x70, 2, 0x80, 2, 2, 2, 2, 2, 2, 2];
const OLD: &str = "Welcome";
const NEW: &str = "Hunt at 8";
const REFUSED: &str = "Guild request refused by the server";

/// The own guild with its message, at this revision.
fn own(message: &str, revision: u64) -> Result<Vec<u8>, String> {
    guild::encode_guild_query_result(&GuildQueryResult::Own(Some(GuildSummary {
        guild: GUILD,
        name: "Night Watch".into(),
        state: 1,
        revision,
        own_rank: 1,
        title: String::new(),
        message: message.into(),
        ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
    })))
    .map_err(fault)
}

/// The guild window's server side (`apps/game-server` guild authority): the first edit is
/// refused, the second one makes revision 4 with the new message.
fn guild_server(kind: u32, payload: &[u8], edits: &mut u8) -> Result<Answer, String> {
    match kind {
        guild::COMMAND_TYPE_GUILD_QUERY
            if guild::decode_guild_query(payload).map_err(fault)? == GuildQuery::Own =>
        {
            let changed = *edits > 1;
            own(if changed { NEW } else { OLD }, if changed { 4 } else { 3 }).map(Answer::accept)
        }
        guild::COMMAND_TYPE_GUILD_TEXT_INTENT => {
            *edits += 1;
            if *edits == 1 {
                return Ok(Answer::reject(Vec::new()));
            }
            guild::encode_guild_intent_result(&GuildIntentResult {
                code: 1,
                guild: GUILD,
                revision: Some(4),
            })
            .map(Answer::accept)
            .map_err(fault)
        }
        _ => Ok(Answer::reject(Vec::new())),
    }
}

fn control(app: &mut App, wanted: fn(&Action) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(&control.action).then_some(entity))
}

fn composer(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
}

/// The lines of the selected tab, as drawn.
fn transcript(app: &App) -> String {
    let world = app.world();
    world
        .resource::<ChatState>()
        .row_entities
        .iter()
        .filter_map(|row| world.get::<EditableText>(*row))
        .map(|row| format!("{}\n", row.value()))
        .collect()
}

fn line(played: &mut Played, part: &str) -> TestResult {
    let mut last = String::new();
    played
        .client
        .wait(part, |app| {
            last = transcript(app);
            last.contains(part)
        })
        .map_err(|error| format!("{error}: {last:?}").into())
}

/// The client's answer above the input; it is no message, so the log does not get it.
fn refused(played: &mut Played) -> TestResult {
    played.client.wait("the refusal above the input", |app| {
        let world = app.world_mut();
        world
            .query_filtered::<(&Text, &Node), With<widgets::ComposerFeedback>>()
            .iter(world)
            .any(|(text, node)| text.0 == REFUSED && node.display == Display::Flex)
    })
}

/// Types the command into the empty message field and presses Enter; returns the sent bytes.
fn set_message(played: &mut Played) -> TestResult<Vec<u8>> {
    let command = format!("!setmotd {NEW}");
    played
        .client
        .option_type("the message field", composer, &command)?;
    for state in [
        bevy::input::ButtonState::Pressed,
        bevy::input::ButtonState::Released,
    ] {
        played
            .client
            .key(KeyCode::Enter, bevy::input::keyboard::Key::Enter, state)?;
    }
    played.sent(guild::COMMAND_TYPE_GUILD_TEXT_INTENT)
}

#[test]
fn the_leader_types_a_new_guild_message_that_nobody_hears() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let snapshot = guild_room::encode_snapshot(&guild_room::GuildChatSnapshot {
                rooms: chat::ChatRoomSet::default(),
                guild: guild_room::GuildRoomState::Member {
                    guild_id: GUILD,
                    rank: 1,
                    motd: OLD.into(),
                },
            })
            .map_err(|error| format!("{error:?}"))?;
            let mut edits = 0;
            let mut played = Played::new(
                size,
                &[
                    6,
                    chat::CAPABILITY_CHAT_V1,
                    guild_room::CAPABILITY_CHAT_GUILD_ROOM_V1,
                    guild::CAPABILITY_GUILD_V1,
                    guild::CAPABILITY_GUILD_TEXT_V1,
                ],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: guild_room::SNAPSHOT_TYPE_GUILD_CHAT_V1,
                    payload: &snapshot,
                }],
                move |kind, payload| guild_server(kind, payload, &mut edits),
            )?;
            played.client.click("Channels", |app| {
                control(app, |action| matches!(action, Action::Channels))
            })?;
            played.client.click("the guild row", |app| {
                control(app, |action| {
                    matches!(
                        action,
                        Action::Entry(ChannelEntry::Local(ChannelTab::Guild))
                    )
                })
            })?;
            played.client.click("Open", |app| {
                control(app, |action| matches!(action, Action::Conversation))
            })?;
            line(&mut played, "Message of the Day: Welcome")?;

            // The edit, the guild, its revision 3 and the text (GuildTextIntent).
            let mut wanted = vec![1];
            wanted.extend_from_slice(&GUILD);
            wanted.extend_from_slice(&3_u64.to_be_bytes());
            wanted.extend_from_slice(NEW.as_bytes());
            assert_eq!(set_message(&mut played)?, wanted);
            refused(&mut played)?;
            assert!(!transcript(&played.client.app).contains(NEW));

            assert_eq!(set_message(&mut played)?, wanted);
            line(&mut played, "Message of the Day: Hunt at 8")?;
            let shown = transcript(&played.client.app);
            assert!(!shown.contains(OLD) && !shown.contains(REFUSED), "{shown}");
            played.client.wait("the empty message field", |app| {
                composer(app)
                    .and_then(|field| app.world().get::<EditableText>(field))
                    .is_some_and(|field| field.value() == "")
            })?;
            assert_eq!(
                played.unread(chat::COMMAND_TYPE_CHAT_INTENT),
                Vec::<Vec<u8>>::new(),
                "nothing is said"
            );
        }
        Ok(())
    })
}
