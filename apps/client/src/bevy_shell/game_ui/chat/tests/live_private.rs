//! Private messages between the server and the console of the whole client.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::input::keyboard::Key;
use commands::Tab;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, line_extended},
};

const CAPABILITIES: [u32; 4] = [
    6,
    chat::CAPABILITY_CHAT_V1,
    line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
    line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
];
const LOCAL: Tab = Tab::Fixed(ConsoleTab::All);
/// The caption of a tab with messages the player has not read.
const UNREAD: Color = Color::srgb_u8(247, 95, 95);

/// The client in the game with Local Chat selected.
fn console(size: [u32; 2]) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let mut live = Live::new(
        size,
        &CAPABILITIES,
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        }],
    )?;
    live.client.wait("the console", |app| {
        Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
            && caption(app, &LOCAL).is_some_and(|(_, _, selected)| selected)
    })?;
    live.private_tabs();
    Ok(live)
}

/// The caption, its colour and whether the tab is selected.
fn caption(app: &mut App, wanted: &Tab) -> Option<(String, Color, bool)> {
    let tab = tab(app, wanted)?;
    let world = app.world();
    let (text, colour) = world
        .get::<Children>(tab)?
        .into_iter()
        .find_map(|child| Some((world.get::<Text>(*child)?, world.get::<TextColor>(*child)?)))?;
    let selected = world.get::<bevy::ui::Checked>(tab).is_some();
    Some((text.0.clone(), colour.0, selected))
}

/// The private-message tabs on the bar.
fn conversations(app: &mut App) -> usize {
    let world = app.world_mut();
    world
        .query::<&Control>()
        .iter(world)
        .filter(|control| {
            matches!(
                control.action,
                Action::Tab(Tab::Channel(ChannelTab::Conversation(_)))
            )
        })
        .count()
}

/// Waits until Local Chat and the ally's tab have these colours; the selected one is white.
fn colours(client: &mut Client, local: Color, ally_tab: Color) -> TestResult {
    client.wait("the colours of the tabs", |app| {
        caption(app, &LOCAL).is_some_and(|(_, colour, _)| colour == local)
            && caption(app, &ally()).is_some_and(|(_, colour, _)| colour == ally_tab)
    })?;
    let app = &mut client.app;
    assert_eq!(
        caption(app, &LOCAL),
        Some(("Local Chat".into(), local, local == widgets::ACTIVE_TAB))
    );
    assert_eq!(
        caption(app, &ally()),
        Some(("Ally".into(), ally_tab, ally_tab == widgets::ACTIVE_TAB))
    );
    assert_eq!(conversations(app), 1);
    Ok(())
}

fn tab(app: &mut App, wanted: &Tab) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(&control.action, Action::Tab(tab) if tab == wanted).then_some(entity)
        })
}

fn ally() -> Tab {
    Tab::Channel(ChannelTab::Conversation("Ally".into()))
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

fn composer(app: &mut App) -> Option<(Entity, String)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field, &EditableText)>()
        .iter(world)
        .find_map(|(entity, field, text)| {
            (*field == Field::Message).then(|| (entity, text.value().to_string()))
        })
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

fn from_ally(text: &str) -> TestResult<Vec<u8>> {
    Ok(chat::encode_chat_line(&ChatLine::Private {
        speaker_name: "Ally".into(),
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?)
}

/// Clicks into the message field, types the text and presses Enter.
fn say(live: &mut Live, text: &str) -> TestResult {
    let (editor, before) = composer(&mut live.client.app).ok_or("message field")?;
    if live.client.app.world().resource::<InputFocus>().get() != Some(editor) {
        live.client.click("the message field", |app| {
            composer(app).map(|(entity, _)| entity)
        })?;
        live.client
            .wait("the message field to take the focus", |app| {
                app.world().resource::<InputFocus>().get() == Some(editor)
            })?;
    }
    for letter in text.chars() {
        // Only the character matters to a text field; the key's place on the keyboard does not.
        let key = match letter {
            ' ' => Key::Space,
            letter => Key::Character(letter.to_string().into()),
        };
        live.tap(
            KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
            key,
        )?;
    }
    let typed = format!("{before}{text}");
    let arrived = live.client.wait("the typed message", |app| {
        composer(app).is_some_and(|(_, text)| text == typed)
    });
    if let Err(error) = arrived {
        let focus = live.client.app.world().resource::<InputFocus>().get();
        let field = composer(&mut live.client.app);
        return Err(format!("{error}: focus {focus:?}, message field {field:?}").into());
    }
    live.tap(KeyCode::Enter, Key::Enter)
}

/// Takes the client's private message to "Ally" as the server does: accepted, then echoed.
fn echo(live: &mut Live, id: u64, revision: u64, text: &str) -> TestResult {
    let intent = chat::encode_chat_intent(&ChatIntent::Private {
        recipient_name: "Ally".into(),
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, chat::COMMAND_TYPE_CHAT_INTENT, &intent)?;
    let accepted = chat::encode_chat_intent_result(&ChatIntentResult {
        disposition: ChatDisposition::Ok,
        wait_seconds: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &accepted)?;
    let line = line_extended::encode_private_echo(&line_extended::PrivateEcho {
        speaker_name: "Knight".into(),
        recipient_name: "Ally".into(),
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    deliver(live, revision, line)
}

fn shows(client: &mut Client, text: &str) -> TestResult {
    client.wait(&format!("the line {text:?}"), |app| {
        transcript(app).contains(text)
    })
}

/// OTClient's defaults (`openPrivateMessagesInTab`): a private message goes to Local Chat and
/// opens no tab of its own.
#[test]
fn a_received_private_message_is_in_local_chat_by_default() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            {
                let world = live.client.app.world_mut();
                let mut owner = world.non_send_mut::<HostOwner>();
                owner.settings.preferences.console =
                    crate::play::ReferencePreferences::default().console;
                owner.settings.preferences.console.levels = false;
            }
            live.client.app.update();
            deliver(&mut live, 1, from_ally("psst")?)?;
            shows(&mut live.client, "Ally: psst")?;
            assert_eq!(conversations(&mut live.client.app), 0);
        }
        Ok(())
    })
}

#[test]
fn a_received_private_message_opens_one_tab_and_marks_it_until_it_is_read() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            assert_eq!(conversations(&mut live.client.app), 0);
            deliver(&mut live, 1, from_ally("psst")?)?;
            colours(&mut live.client, widgets::ACTIVE_TAB, UNREAD)?;

            live.client
                .click("the sender's tab", |app| tab(app, &ally()))?;
            shows(&mut live.client, "psst")?;
            colours(&mut live.client, widgets::INACTIVE_TAB, widgets::ACTIVE_TAB)?;

            // Another message from the same player marks the tab that is already open.
            live.client.click("Local Chat", |app| tab(app, &LOCAL))?;
            colours(&mut live.client, widgets::ACTIVE_TAB, widgets::INACTIVE_TAB)?;
            deliver(&mut live, 2, from_ally("still there?")?)?;
            colours(&mut live.client, widgets::ACTIVE_TAB, UNREAD)?;
        }
        Ok(())
    })
}

/// OTClient's `addPrivateText`: the sent line goes to the player's tab, or to the default tab
/// when the player has none; the command itself opens no tab.
#[test]
fn a_starred_name_sends_a_private_message_to_that_player_and_keeps_the_name() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            say(&mut live, "*Ally* to the depot")?;
            echo(&mut live, 1, 1, "to the depot")?;
            shows(&mut live.client, "to the depot")?;
            live.client.wait("the kept name", |app| {
                composer(app).is_some_and(|(_, text)| text == "*Ally* ")
            })?;
            assert_eq!(conversations(&mut live.client.app), 0);

            deliver(&mut live, 2, from_ally("hello")?)?;
            live.client
                .wait("the player's tab", |app| tab(app, &ally()).is_some())?;
            say(&mut live, "how are you?")?;
            echo(&mut live, 2, 3, "how are you?")?;
            live.client
                .click("the player's tab", |app| tab(app, &ally()))?;
            shows(&mut live.client, "how are you?")?;
            shows(&mut live.client, "hello")?;
        }
        Ok(())
    })
}

/// The text field belongs to the selected tab: a refused private line never becomes a draft of
/// Local Chat, where the next Enter would say it aloud.
#[test]
fn a_refused_private_line_does_not_return_to_local_chat() -> TestResult {
    scenario(|| {
        let refuse = |live: &mut Live, id: u64| -> TestResult {
            let intent = chat::encode_chat_intent(&ChatIntent::Private {
                recipient_name: "Ally".into(),
                text: "secret".into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(id, chat::COMMAND_TYPE_CHAT_INTENT, &intent)?;
            let refused = chat::encode_chat_intent_result(&ChatIntentResult {
                disposition: ChatDisposition::Rejected,
                wait_seconds: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server.accept(id, &refused)?;
            live.client.wait("the answer", |app| {
                app.world().resource::<ChatState>().awaiting.is_empty()
            })
        };
        let mut live = console(SIZES[0])?;
        deliver(&mut live, 1, from_ally("psst")?)?;
        live.client
            .wait("the ally's tab", |app| tab(app, &ally()).is_some())?;
        for (id, stays) in [(1, true), (2, false)] {
            live.client
                .click("the ally's tab", |app| tab(app, &ally()))?;
            say(&mut live, if stays { "secret" } else { "" })?;
            if !stays {
                live.client.click("Local Chat", |app| tab(app, &LOCAL))?;
            }
            refuse(&mut live, id)?;
            // The text field takes an edit over with one of the next frames.
            for _ in 0..3 {
                live.client.app.update();
            }
            let text = composer(&mut live.client.app).map(|(_, text)| text);
            assert_eq!(text.as_deref(), Some(if stays { "secret" } else { "" }));
        }
        Ok(())
    })
}
