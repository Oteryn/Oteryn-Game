//! Channel lines from the server on the console of the whole client: the tab and the colour.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use commands::Tab;
use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{
        self, ChatLine, ChatRoom, ChatRoomSet, ChatSpeaker, ChatSpeechMode, guild_room,
        line_extended, private_channel, public_channels,
    },
    npc_service::{self, NpcConversation, NpcConversationState, NpcTradeWindow},
    presentation,
    world_spatial::ActorPosition,
    world_spatial_entities::EntityRef,
};
use std::num::NonZeroU64;

const GUILD_ID: [u8; 16] = [2, 2, 2, 2, 2, 2, 0x70, 2, 0x80, 2, 2, 2, 2, 2, 2, 2];
// OTClient's colours of its SpeakTypesSettings.
const YELLOW: Color = Color::srgb_u8(255, 255, 0);
const ORANGE: Color = Color::srgb_u8(246, 167, 49);
const RED: Color = Color::srgb_u8(245, 94, 94);
const PRIVATE_RECEIVED: Color = Color::srgb_u8(95, 247, 247);
const PRIVATE_SENT: Color = Color::srgb_u8(159, 157, 253);

pub(super) fn tab(app: &mut App, wanted: &Tab) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(&control.action, Action::Tab(tab) if tab == wanted).then_some(entity)
        })
}

/// The lines of the selected tab, as drawn, and their colours.
fn rows(app: &App) -> Vec<(String, Color)> {
    let world = app.world();
    world
        .resource::<ChatState>()
        .row_entities
        .iter()
        .filter_map(|row| {
            let text = world.get::<EditableText>(*row)?.value().to_string();
            Some((text, world.get::<TextColor>(*row)?.0))
        })
        .collect()
}

fn colour(app: &App, text: &str) -> Option<Color> {
    rows(app)
        .into_iter()
        .find_map(|(line, colour)| line.contains(text).then_some(colour))
}

pub(super) fn shows(app: &App, text: &str) -> bool {
    colour(app, text).is_some()
}

/// Clicks the tab and waits until the console shows it.
pub(super) fn open(live: &mut Live, wanted: &Tab) -> TestResult {
    live.client
        .click(&format!("the tab {wanted:?}"), |app| tab(app, wanted))?;
    live.client
        .wait(&format!("the open tab {wanted:?}"), |app| {
            tab(app, wanted)
                .is_some_and(|entity| app.world().get::<bevy::ui::Checked>(entity).is_some())
        })
}

/// The start of the game: Local Chat selected, the Server Log and Loot tabs on the bar.
pub(super) fn ready(live: &mut Live) -> TestResult {
    live.client.wait("the console", |app| {
        Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
            && tab(app, &local())
                .is_some_and(|entity| app.world().get::<bevy::ui::Checked>(entity).is_some())
            && [ChannelTab::ServerLog, ChannelTab::Loot]
                .into_iter()
                .all(|channel| tab(app, &Tab::Channel(channel)).is_some())
    })
}

pub(super) fn local() -> Tab {
    Tab::Fixed(ConsoleTab::All)
}

fn world_room() -> Tab {
    Tab::Channel(ChannelTab::Room(ChatRoom::World))
}

fn guild() -> Tab {
    Tab::Channel(ChannelTab::Guild)
}

/// A guild member in the World room, with both channels open and Local Chat selected.
fn member(size: [u32; 2], rank: u8) -> TestResult<Live> {
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::World);
    let snapshot = guild_room::encode_snapshot(&guild_room::GuildChatSnapshot {
        rooms,
        guild: guild_room::GuildRoomState::Member {
            guild_id: GUILD_ID,
            rank,
            motd: "Welcome".into(),
        },
    })
    .map_err(|error| format!("{error:?}"))?;
    let mut live = Live::new(
        size,
        &[
            6,
            chat::CAPABILITY_CHAT_V1,
            guild_room::CAPABILITY_CHAT_GUILD_ROOM_V1,
            // A monster's speech comes with the ambient sounds; without them it ends the session.
            presentation::CAPABILITY_AMBIENT_SOUND_V1,
            line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
        ],
        &[
            DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: guild_room::SNAPSHOT_TYPE_GUILD_CHAT_V1,
                payload: &snapshot,
            },
            DomainSnapshot {
                domain_id: presentation::STATE_DOMAIN_AMBIENT_SOUND,
                revision: 0,
                snapshot_type: 1,
                payload: &[],
            },
        ],
    )?;
    ready(&mut live)?;
    live.client.wait("the guild channel", |app| {
        Live::play(app).is_some_and(|play| play.link.open_guild_chat())
    })?;
    live.client.wait("both channel tabs", |app| {
        tab(app, &world_room()).is_some() && tab(app, &guild()).is_some()
    })?;
    open(&mut live, &local())?;
    Ok(live)
}

/// The client in the game with these rooms, Local Chat selected.
pub(super) fn console(
    size: [u32; 2],
    capabilities: &[u32],
    rooms: ChatRoomSet,
) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(rooms);
    let mut live = Live::new(
        size,
        capabilities,
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        }],
    )?;
    ready(&mut live)?;
    Ok(live)
}

/// The server's line, numbered with the revision it creates.
fn deliver(live: &mut Live, revision: u64, mut line: Vec<u8>) -> TestResult {
    line_extended::append_line_sequence(&mut line, revision)
        .map_err(|error| format!("{error:?}"))?;
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        revision - 1,
        chat::DELTA_TYPE_CHAT_LINE_V1,
        &line,
    )
}

pub(super) fn line(live: &mut Live, revision: u64, line: &ChatLine) -> TestResult {
    let line = chat::encode_chat_line(line).map_err(|error| format!("{error:?}"))?;
    deliver(live, revision, line)
}

fn guild_line(rank: u8, text: &str) -> ChatLine {
    ChatLine::Guild(guild_room::GuildChatLine {
        guild_id: GUILD_ID,
        rank,
        speaker_name: "Ally".into(),
        text: text.into(),
    })
}

fn room_line(room: ChatRoom, text: &str) -> ChatLine {
    ChatLine::Room {
        room,
        speaker_name: "Ally".into(),
        text: text.into(),
    }
}

pub(super) fn speech(mode: ChatSpeechMode, text: &str) -> TestResult<ChatLine> {
    Ok(ChatLine::Local {
        speaker: ChatSpeaker {
            identity: GUILD_ID,
            generation: NonZeroU64::new(7).ok_or("generation")?,
        },
        speaker_name: "Ally".into(),
        mode,
        text: text.into(),
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
    })
}

/// The open tab shows the line in this colour.
fn drawn(live: &mut Live, text: &str, expected: Color) -> TestResult {
    live.client
        .wait(&format!("the line {text:?}"), |app| shows(app, text))?;
    assert_eq!(colour(&live.client.app, text), Some(expected), "{text:?}");
    Ok(())
}

#[test]
fn a_guild_line_and_a_room_line_each_reach_their_own_channel_tab() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = member(size, 3)?;
            line(&mut live, 1, &guild_line(3, "hunt at eight"))?;
            line(&mut live, 2, &room_line(ChatRoom::World, "good morning"))?;

            open(&mut live, &world_room())?;
            live.client
                .wait("the room line", |app| shows(app, "good morning"))?;
            assert!(!shows(&live.client.app, "hunt at eight"));

            open(&mut live, &guild())?;
            live.client
                .wait("the guild line", |app| shows(app, "hunt at eight"))?;
            assert!(!shows(&live.client.app, "good morning"));
        }
        Ok(())
    })
}

/// This client's Local Chat shows every received line; see `FIXED_TABS` in the console state.
#[test]
fn local_chat_also_shows_the_channel_lines() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = member(size, 3)?;
            line(&mut live, 1, &guild_line(3, "hunt at eight"))?;
            line(&mut live, 2, &room_line(ChatRoom::World, "good morning"))?;
            line(&mut live, 3, &speech(ChatSpeechMode::Say, "hello")?)?;
            live.client.wait("the three lines", |app| {
                ["hunt at eight", "good morning", "hello"]
                    .into_iter()
                    .all(|text| shows(app, text))
            })?;
        }
        Ok(())
    })
}

#[test]
fn speech_and_channel_lines_are_yellow() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = member(size, 3)?;
            let modes = [
                (ChatSpeechMode::Say, "a word"),
                (ChatSpeechMode::Whisper, "a secret"),
                (ChatSpeechMode::Yell, "A CALL"),
            ];
            for (revision, (mode, text)) in (1_u64..).zip(modes) {
                line(&mut live, revision, &speech(mode, text)?)?;
                drawn(&mut live, text, YELLOW)?;
            }
            line(&mut live, 4, &room_line(ChatRoom::World, "good morning"))?;
            line(&mut live, 5, &guild_line(3, "hunt at eight"))?;
            open(&mut live, &world_room())?;
            drawn(&mut live, "good morning", YELLOW)?;
            open(&mut live, &guild())?;
            drawn(&mut live, "hunt at eight", YELLOW)?;
        }
        Ok(())
    })
}

/// OTClient's `hideInConsole`: monster talk is on the map only.
#[test]
fn a_monster_does_not_speak_in_the_console() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = member(size, 3)?;
            line(&mut live, 1, &speech(ChatSpeechMode::MonsterSay, "Meep!")?)?;
            line(&mut live, 2, &speech(ChatSpeechMode::Say, "a rat!")?)?;
            drawn(&mut live, "a rat!", YELLOW)?;
            assert!(!shows(&live.client.app, "Meep!"));
        }
        Ok(())
    })
}

/// OTClient's `privateNpcToPlayer` has the colour of a received private message.
#[test]
fn an_npc_answers_in_the_npc_colour() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let error = |error| format!("{error:?}");
            let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
            let closed =
                npc_service::encode_npc_conversation(&NpcConversation::default()).map_err(error)?;
            let window =
                npc_service::encode_npc_trade_window(&NpcTradeWindow::default()).map_err(error)?;
            let mut live = Live::new(
                size,
                &[
                    npc_service::CAPABILITY_NPC_SERVICE_V1,
                    6,
                    chat::CAPABILITY_CHAT_V1,
                ],
                &[
                    DomainSnapshot {
                        domain_id: npc_service::STATE_DOMAIN_NPC_CONVERSATION,
                        revision: 0,
                        snapshot_type: npc_service::SNAPSHOT_TYPE_NPC_CONVERSATION_V1,
                        payload: &closed,
                    },
                    DomainSnapshot {
                        domain_id: npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW,
                        revision: 0,
                        snapshot_type: npc_service::SNAPSHOT_TYPE_NPC_TRADE_WINDOW_V1,
                        payload: &window,
                    },
                    DomainSnapshot {
                        domain_id: chat::STATE_DOMAIN_CHAT,
                        revision: 0,
                        snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                        payload: &rooms,
                    },
                ],
            )?;
            ready(&mut live)?;
            let answer = npc_service::encode_npc_conversation(&NpcConversation {
                open: Some((
                    EntityRef {
                        identity: GUILD_ID,
                        generation: 7,
                    },
                    NpcConversationState::Open,
                )),
                lines: vec!["Welcome, traveller.".into()],
            })
            .map_err(error)?;
            live.server.push(
                npc_service::STATE_DOMAIN_NPC_CONVERSATION,
                0,
                npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
                &answer,
            )?;
            live.client.wait("the answer", |app| {
                Live::play(app)
                    .is_some_and(|play| !play.link.chat_panel().console.npc_lines.is_empty())
            })?;
            // The player closes the conversation window and reads the NPC tab.
            let link = live.client.link()?;
            link.npc_dialogue_close();
            link.chat_open_entry(&ChannelEntry::Local(ChannelTab::Npc));
            drawn(&mut live, "Welcome, traveller.", PRIVATE_RECEIVED)?;
        }
        Ok(())
    })
}

/// The server sends the speech of a guild leader in OTClient's `channelOrange`.
#[test]
fn a_guild_leader_speaks_in_the_channel_orange() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = member(size, 3)?;
            line(&mut live, 1, &guild_line(1, "hear me"))?;
            open(&mut live, &guild())?;
            drawn(&mut live, "hear me", ORANGE)?;
        }
        Ok(())
    })
}

#[test]
fn received_and_sent_private_lines_have_their_own_colours() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(
                size,
                &[
                    6,
                    chat::CAPABILITY_CHAT_V1,
                    line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
                    line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
                ],
                ChatRoomSet::default(),
            )?;
            live.private_tabs();
            let received = ChatLine::Private {
                speaker_name: "Ally".into(),
                text: "where are you?".into(),
            };
            line(&mut live, 1, &received)?;
            let ally = Tab::Channel(ChannelTab::Conversation("Ally".into()));
            live.client
                .wait("the sender's tab", |app| tab(app, &ally).is_some())?;
            let sent = line_extended::encode_private_echo(&line_extended::PrivateEcho {
                speaker_name: "Knight".into(),
                recipient_name: "Ally".into(),
                text: "at the depot".into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            deliver(&mut live, 2, sent)?;
            open(&mut live, &ally)?;
            live.client.wait("both private lines", |app| {
                shows(app, "where are you?") && shows(app, "at the depot")
            })?;
            assert_eq!(
                ["where are you?", "at the depot"].map(|text| colour(&live.client.app, text)),
                [Some(PRIVATE_RECEIVED), Some(PRIVATE_SENT)]
            );
        }
        Ok(())
    })
}

#[test]
fn the_gamemaster_channel_speaks_in_the_channel_red() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut rooms = ChatRoomSet::default();
            rooms.insert(ChatRoom::Gamemaster);
            let mut live = console(
                size,
                &[
                    6,
                    chat::CAPABILITY_CHAT_V1,
                    private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1,
                    public_channels::CAPABILITY_CHAT_PUBLIC_CHANNELS_V1,
                    line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
                ],
                rooms,
            )?;
            let room = Tab::Channel(ChannelTab::Room(ChatRoom::Gamemaster));
            live.client
                .wait("the room's tab", |app| tab(app, &room).is_some())?;
            line(&mut live, 1, &room_line(ChatRoom::Gamemaster, "to order"))?;
            open(&mut live, &room)?;
            drawn(&mut live, "to order", RED)?;
        }
        Ok(())
    })
}
