//! The channel list, the player's own private channel and the ignore list, on a real session.
use super::{
    super::*,
    batch9_channels::{local, open, ready, shows, tab},
};
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
        },
        game_ui::live_client_tests::{Live, Server},
        ui::toolbar::grid::ControlButton,
    },
    play::PlayLink,
};
use commands::Tab;
use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{
        self, ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, ChatRoom, ChatRoomSet,
        line_extended,
        private_channel::{
            CAPABILITY_CHAT_PRIVATE_CHANNEL_V1, ChatChannelList, DELTA_TYPE_CHAT_CHANNEL_LIST_V1,
            PrivateChannelIntent, encode_channel_list,
        },
    },
};
use std::time::Duration;

fn rooms(open: &[ChatRoom]) -> ChatRoomSet {
    let mut rooms = ChatRoomSet::default();
    for room in open {
        rooms.insert(*room);
    }
    rooms
}

/// The client in the game with the chat and these further capabilities, in no channel.
/// The toolbar has the button of the private channels.
fn join(size: [u32; 2], further: &[u32]) -> TestResult<Live> {
    let open = chat::encode_chat_rooms(ChatRoomSet::default());
    let mut capabilities = vec![6, chat::CAPABILITY_CHAT_V1];
    capabilities.extend(further);
    let (play, server) = Server::admit(
        &capabilities,
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &open,
        }],
    )?;
    let client = Client::new(size, |owner, _| {
        owner.play = Some(play);
        owner.settings.preferences.toolbar_order = Some(vec!["private".into()]);
        let console = &mut owner.settings.preferences.console;
        console.levels = false;
        // The option that opens a tab for each private message.
        console.auto_private_tabs = true;
        Ok(())
    })?;
    let mut live = Live { client, server };
    ready(&mut live)?;
    Ok(live)
}

/// The server hears exactly this as the next command and agrees.
fn agreed(live: &mut Live, id: u64, intent: &ChatIntent) -> TestResult {
    let intent = chat::encode_chat_intent(intent).map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, chat::COMMAND_TYPE_CHAT_INTENT, &intent)?;
    let accepted = chat::encode_chat_intent_result(&ChatIntentResult {
        disposition: ChatDisposition::Ok,
        wait_seconds: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &accepted)
}

/// Sends the channel list that takes the chat from this revision to the next one.
fn list(live: &mut Live, revision: u64, own_channel: Option<u16>) -> TestResult {
    let list = encode_channel_list(&ChatChannelList {
        public_rooms: rooms(&[
            ChatRoom::World,
            ChatRoom::English,
            ChatRoom::Help,
            ChatRoom::Advertising,
        ]),
        own_channel,
        invited: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        revision,
        DELTA_TYPE_CHAT_CHANNEL_LIST_V1,
        &list,
    )
}

fn control(app: &mut App, wanted: impl Fn(&Action) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(&control.action).then_some(entity))
}

fn row(app: &mut App, wanted: ChatRoom) -> Option<Entity> {
    control(
        app,
        |action| matches!(action, Action::Entry(ChannelEntry::Room(room)) if *room == wanted),
    )
}

fn room_tab(app: &mut App, room: ChatRoom) -> Option<Entity> {
    tab(app, &Tab::Channel(ChannelTab::Room(room)))
}

/// OTClient opens the double-clicked row of the list (`console.lua`, `onDoubleClick`).
#[test]
fn a_double_click_on_a_row_of_the_channel_list_opens_that_channel() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size, &[CAPABILITY_CHAT_PRIVATE_CHANNEL_V1])?;
            // A loaded machine may draw one frame slower than a double click takes.
            live.client
                .app
                .world_mut()
                .resource_mut::<bevy::picking::PickingSettings>()
                .multi_click_interval = Duration::from_secs(600);
            list(&mut live, 0, None)?;
            live.client.wait("the channel list", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_private_panel().list.is_some())
            })?;
            live.client.click("Channels", |app| {
                control(app, |action| matches!(action, Action::Channels))
            })?;
            for _ in 0..2 {
                live.client
                    .click("the Help row", |app| row(app, ChatRoom::Help))?;
            }
            agreed(&mut live, 1, &ChatIntent::OpenRoom(ChatRoom::Help))?;
            live.server.push(
                chat::STATE_DOMAIN_CHAT,
                1,
                chat::DELTA_TYPE_CHAT_ROOMS_V1,
                &chat::encode_chat_rooms(rooms(&[ChatRoom::Help])),
            )?;
            live.client
                .shown("the Help tab", |app| room_tab(app, ChatRoom::Help))?;
            for room in [ChatRoom::World, ChatRoom::English, ChatRoom::Advertising] {
                assert!(room_tab(&mut live.client.app, room).is_none(), "{room:?}");
            }
            let console = live.client.link()?.chat_panel().console;
            assert_eq!(console.current, Some(ChannelTab::Room(ChatRoom::Help)));
            assert!(!console.dialog.open, "the channel list stayed open");
        }
        Ok(())
    })
}

/// The field below this label of the private-channel window.
fn field_below(app: &mut App, label: &str) -> Option<Entity> {
    let world = app.world_mut();
    let (label, parent) = world
        .query::<(Entity, &Text, &ChildOf)>()
        .iter(world)
        .find_map(|(entity, text, parent)| {
            (text.0 == label).then_some((entity, parent.parent()))
        })?;
    let siblings = world.get::<Children>(parent)?;
    let at = siblings.iter().position(|child| child == label)?;
    siblings.iter().nth(at + 1)
}

/// The answered request no longer holds the window's buttons.
fn free(live: &mut Live) -> TestResult {
    live.client.wait("the answer", |app| {
        Live::play(app).is_some_and(|play| !play.link.chat_private_panel().pending)
    })
}

/// Clicks a button of the private-channel window that asks the server.
fn ask(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))?;
    live.client.wait("the request", |app| {
        Live::play(app).is_some_and(|play| play.link.chat_private_panel().pending)
    })
}

#[test]
fn the_player_creates_a_channel_and_invites_and_excludes_the_typed_names() -> TestResult {
    let private = ChatIntent::PrivateChannel;
    scenario(move || {
        for size in SIZES {
            let mut live = join(size, &[CAPABILITY_CHAT_PRIVATE_CHANNEL_V1])?;
            live.client.click("Private Channels", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &ControlButton)>()
                    .iter(world)
                    .find_map(|(entity, button)| {
                        matches!(button, ControlButton::Grid(control)
                            if control.id() == "private")
                        .then_some(entity)
                    })
            })?;
            agreed(&mut live, 1, &private(PrivateChannelIntent::List))?;
            list(&mut live, 0, None)?;
            free(&mut live)?;
            ask(&mut live, "Create/Open own")?;
            agreed(&mut live, 2, &private(PrivateChannelIntent::Create))?;
            list(&mut live, 1, Some(100))?;
            free(&mut live)?;
            live.client.option_reads("Own channel: 100")?;

            let name = |app: &mut App| field_below(app, "Player name");
            live.client.option_type("the name", name, "Bob")?;
            ask(&mut live, "Invite player")?;
            let invite = PrivateChannelIntent::Invite { name: "Bob".into() };
            agreed(&mut live, 3, &private(invite))?;
            free(&mut live)?;

            live.client.option_type("the name", name, "Cora")?;
            ask(&mut live, "Exclude player")?;
            let exclude = PrivateChannelIntent::Exclude {
                name: "Cora".into(),
            };
            agreed(&mut live, 4, &private(exclude))?;
            free(&mut live)?;
        }
        Ok(())
    })
}

/// The first part of the column under this heading of the Ignore List window that fits.
fn in_column(
    app: &mut App,
    heading: &str,
    wanted: impl Fn(&World, Entity) -> bool,
) -> Option<Entity> {
    let world = app.world_mut();
    let column = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, parent)| (text.0 == heading).then_some(parent.parent()))?;
    let mut open = vec![column];
    while let Some(entity) = open.pop() {
        if wanted(world, entity) {
            return Some(entity);
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter().rev());
        }
    }
    None
}

fn button_in_column(app: &mut App, heading: &str, caption: &str) -> Option<Entity> {
    in_column(app, heading, |world, entity| {
        world.get::<bevy::ui_widgets::Button>(entity).is_some()
            && world.get::<Children>(entity).is_some_and(|children| {
                children.iter().any(|child| {
                    world
                        .get::<Text>(child)
                        .is_some_and(|text| text.0 == caption)
                })
            })
    })
}

/// Adds Ally to the list under this heading of the Ignore List window and closes the window.
fn add_ally(live: &mut Live, heading: &str, listed: fn(&PlayLink) -> bool) -> TestResult {
    let client = &mut live.client;
    client.click("the Ignore List button", |app| {
        named(app, "chat.ignore-list")
    })?;
    client.option_type(
        "the name",
        |app| {
            in_column(app, heading, |world, entity| {
                world.get::<EditableText>(entity).is_some()
            })
        },
        "Ally",
    )?;
    client.option_press("Add", |app| button_in_column(app, heading, "Add"))?;
    client.wait("the listed name", |app| {
        Live::play(app).is_some_and(|play| listed(&play.link))
    })?;
    client.option_press("Close", |app| button_captioned(app, "Close"))?;
    client.wait("the window closed", |app| {
        in_column(app, heading, |_, _| true).is_none()
    })
}

/// The server's private message that takes the chat to this revision.
fn private_message(live: &mut Live, revision: u64, from: &str, text: &str) -> TestResult {
    let mut line = chat::encode_chat_line(&ChatLine::Private {
        speaker_name: from.into(),
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    line_extended::append_line_sequence(&mut line, revision)
        .map_err(|error| format!("{error:?}"))?;
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        revision - 1,
        chat::DELTA_TYPE_CHAT_LINE_V1,
        &line,
    )
}

fn conversation(name: &str) -> Tab {
    Tab::Channel(ChannelTab::Conversation(name.into()))
}

/// OTClient's `onTalk` drops the line of an ignored player before it opens a tab, unless the
/// player is also on the list of allowed players.
#[test]
fn an_ignored_player_s_private_message_is_not_shown_until_the_player_is_allowed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(
                size,
                &[
                    line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
                    line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
                ],
            )?;
            add_ally(&mut live, "Ignored Players:", |link| {
                link.chat_panel().console.communication.ignored.len() == 1
            })?;
            private_message(&mut live, 1, "Ally", "cheap gold")?;
            private_message(&mut live, 2, "Bob", "are you there?")?;
            live.client
                .wait("Bob's tab", |app| tab(app, &conversation("Bob")).is_some())?;
            assert!(tab(&mut live.client.app, &conversation("Ally")).is_none());
            open(&mut live, &local())?;
            live.client
                .wait("Bob's line", |app| shows(app, "are you there?"))?;
            assert!(!shows(&live.client.app, "cheap gold"));

            add_ally(&mut live, "Allowed Players:", |link| {
                link.chat_panel().console.communication.whitelist.len() == 1
            })?;
            private_message(&mut live, 3, "Ally", "sorry")?;
            open(&mut live, &conversation("Ally"))?;
            live.client.wait("Ally's line", |app| shows(app, "sorry"))?;
        }
        Ok(())
    })
}

/// `onTalk` drops the line itself, so nothing of it is left once the player is allowed again.
#[test]
fn a_message_that_arrived_while_the_player_was_ignored_stays_hidden() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(
                size,
                &[
                    line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
                    line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
                ],
            )?;
            add_ally(&mut live, "Ignored Players:", |link| {
                link.chat_panel().console.communication.ignored.len() == 1
            })?;
            private_message(&mut live, 1, "Ally", "cheap gold")?;
            private_message(&mut live, 2, "Bob", "are you there?")?;
            live.client
                .wait("Bob's tab", |app| tab(app, &conversation("Bob")).is_some())?;
            add_ally(&mut live, "Allowed Players:", |link| {
                link.chat_panel().console.communication.whitelist.len() == 1
            })?;
            private_message(&mut live, 3, "Ally", "sorry")?;
            for shown in [conversation("Ally"), local()] {
                open(&mut live, &shown)?;
                live.client.wait("Ally's line", |app| shows(app, "sorry"))?;
                assert!(!shows(&live.client.app, "cheap gold"));
            }
        }
        Ok(())
    })
}

/// OTClient lists the name as it was typed and finds it in any case (`isIgnored`).
#[test]
fn the_ignore_list_shows_the_typed_capitals_and_matches_any_case() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size, &[line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1])?;
            add_ally(&mut live, "Ignored Players:", |link| {
                link.chat_panel().console.communication.ignored.len() == 1
            })?;
            private_message(&mut live, 1, "ALLY", "cheap gold")?;
            private_message(&mut live, 2, "Bob", "are you there?")?;
            open(&mut live, &local())?;
            live.client
                .wait("Bob's line", |app| shows(app, "are you there?"))?;
            assert!(!shows(&live.client.app, "cheap gold"));
            live.client.click("the Ignore List button", |app| {
                named(app, "chat.ignore-list")
            })?;
            live.client.shown("the name as it was typed", |app| {
                in_column(app, "Ignored Players:", |world, entity| {
                    world
                        .get::<Text>(entity)
                        .is_some_and(|text| text.0 == "Ally")
                })
            })?;
        }
        Ok(())
    })
}
