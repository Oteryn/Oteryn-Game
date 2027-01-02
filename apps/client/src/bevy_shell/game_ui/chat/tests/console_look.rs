//! The places of the chat, of its buttons and of its two windows, measured in the original at
//! 100%.
use super::super::*;
use super::batch9_channels::{local, tab};
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, one_to_one, options_page::named, scenario,
    },
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::{ChatLine, ChatRoomSet};

fn conversation() -> commands::Tab {
    commands::Tab::Channel(ChannelTab::Conversation("Ally".into()))
}

fn console(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, outbox| {
        one_to_one(owner, size);
        bevy_chat_fixture(
            outbox,
            ChatRoomSet::default(),
            vec![ChatLine::Private {
                speaker_name: "Ally".into(),
                text: "Mind the stairs.".into(),
            }],
        );
        Ok(())
    })?;
    let link = client.link()?;
    link.chat_open_conversation("Ally");
    link.chat_console_tab(ConsoleTab::All);
    client.drain();
    Ok(client)
}

fn node<F: bevy::ecs::query::QueryFilter>(app: &mut App) -> Option<Entity> {
    app.world_mut()
        .query_filtered::<Entity, F>()
        .single(app.world())
        .ok()
}

fn place<F: bevy::ecs::query::QueryFilter>(client: &mut Client, what: &str) -> TestResult<Rect> {
    Ok(client.shown(what, node::<F>)?.1)
}

fn tool(app: &mut App, wanted: fn(&Action) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(&control.action).then_some(entity))
}

/// Close, server messages, channels, ignore list: the order from the left.
const TOOLS: [fn(&Action) -> bool; 4] = [
    |action| matches!(action, Action::Close),
    |action| matches!(action, Action::Link(widgets::ChatLink::ServerMessages)),
    |action| matches!(action, Action::Channels),
    |action| matches!(action, Action::Link(widgets::ChatLink::IgnoreList)),
];

const FOOTER: [fn(&Action) -> bool; 2] = [
    |action| matches!(action, Action::Conversation),
    |action| matches!(action, Action::ChannelCancel),
];

fn displayed(client: &mut Client) -> TestResult<Vec<bool>> {
    TOOLS
        .iter()
        .map(|wanted| -> TestResult<bool> {
            let entity = tool(&mut client.app, *wanted).ok_or("a chat button")?;
            let node = client.app.world().get::<Node>(entity).ok_or("its node")?;
            Ok(node.display != Display::None)
        })
        .collect()
}

#[test]
fn the_tabs_the_log_and_the_input_stand_where_the_original_has_them() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = console(size)?;
            let chat = place::<With<ChatRoot>>(&mut client, "the chat")?;
            // The frame of the chat is two pixels wide on every side.
            let [left, right] = [chat.min.x - 2., chat.max.x + 2.];
            let (_, first) = client.shown("Local Chat", |app| tab(app, &local()))?;
            let (_, second) = client.shown("the other tab", |app| tab(app, &conversation()))?;
            assert_eq!(first.size(), Vec2::new(96., 18.));
            assert_eq!(first.min.x - left, 18.);
            // The rooms the session opened stand between the two.
            let between = second.min.x - first.min.x;
            assert!(between >= 96. && between % 96. == 0., "{between}");

            let log = place::<With<HistoryScroll>>(&mut client, "the log")?;
            assert_eq!(log.min.y - first.max.y, 2.);
            assert_eq!([log.min.x - left, right - log.max.x], [4., 4.]);

            let voice = place::<With<ModeButton>>(&mut client, "the voice button")?;
            let input = place::<With<widgets::InputArea>>(&mut client, "the input")?;
            let mode = place::<With<ChatModeButton>>(&mut client, "Chat On")?;
            assert_eq!(voice.size(), Vec2::splat(16.));
            assert_eq!(voice.min.x - left, 4.);
            assert_eq!(input.min.x - left, 22.);
            assert_eq!(input.height(), 16.);
            assert_eq!(input.min.y - log.max.y, 3.);
            assert_eq!(chat.max.y - input.max.y, 3.);
            assert_eq!(mode.min.x - input.max.x, 2.);
            assert_eq!(mode.size(), Vec2::new(64., 16.));
            assert_eq!(right - mode.max.x, 4.);
        }
        Ok(())
    })
}

#[test]
fn the_log_has_the_ground_of_the_stone_and_lines_15_pixels_apart() -> TestResult {
    scenario(|| {
        let mut client = console(SIZES[0])?;
        let world = client.app.world_mut();
        for ground in world
            .query_filtered::<&BackgroundColor, Or<(With<HistoryScroll>, With<MirrorPane>)>>()
            .iter(world)
        {
            assert_eq!(ground.0, Color::srgb_u8(70, 71, 71));
        }
        assert_eq!(
            world
                .query_filtered::<&BackgroundColor, With<widgets::InputArea>>()
                .single(world)?
                .0,
            Color::srgb_u8(54, 54, 54)
        );
        let heights: Vec<_> = world
            .query_filtered::<&bevy::text::LineHeight, With<Transcript>>()
            .iter(world)
            .copied()
            .collect();
        assert!(!heights.is_empty());
        for height in heights {
            assert_eq!(height, bevy::text::LineHeight::RelativeToFont(15. / 11.));
        }
        Ok(())
    })
}

/// Local Chat has the channel and ignore buttons; an opened channel adds Close and the server
/// messages before them and has no voice.
#[test]
fn a_channel_adds_two_buttons_and_hides_the_voice_of_local_speech() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = console(size)?;
            client.shown("the voice button", node::<With<ModeButton>>)?;
            assert_eq!(displayed(&mut client)?, [false, false, true, true]);
            let before = place::<With<widgets::InputArea>>(&mut client, "the input")?;

            client.click("the other tab", |app| tab(app, &conversation()))?;
            client.wait("the voice hidden", |app| {
                node::<With<ModeButton>>(app)
                    .and_then(|voice| app.world().get::<Visibility>(voice))
                    .is_some_and(|shown| *shown == Visibility::Hidden)
            })?;
            assert_eq!(displayed(&mut client)?, [true; 4]);
            let mut starts = Vec::new();
            for wanted in TOOLS {
                let (_, button) = client.shown("a chat button", |app| tool(app, wanted))?;
                assert_eq!(button.size(), Vec2::splat(16.));
                starts.push(button.min.x);
            }
            let first = starts[0];
            assert_eq!(starts, [first, first + 16., first + 32., first + 48.]);
            let after = place::<With<widgets::InputArea>>(&mut client, "the input")?;
            assert_eq!(after, before);

            client.click("Close", |app| tool(app, TOOLS[0]))?;
            client.wait("the tab closed", |app| tab(app, &conversation()).is_none())?;
            client.shown("the voice button", node::<With<ModeButton>>)?;
            assert_eq!(displayed(&mut client)?, [false, false, true, true]);
        }
        Ok(())
    })
}

#[test]
fn the_tab_menu_switches_the_server_messages() -> TestResult {
    scenario(|| {
        let mut client = console(SIZES[0])?;
        for (entry, shown) in [
            ("Hide Server Messages", false),
            ("Show Server Messages", true),
        ] {
            client.player_right_click("the tab", |app| tab(app, &conversation()))?;
            client.choose(entry)?;
            let console = client.link()?.chat_panel().console;
            assert_eq!(console.show_server_messages, shown);
        }
        Ok(())
    })
}

#[test]
fn the_channel_window_has_the_size_and_places_of_the_original() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = console(size)?;
            client.click("Channels", |app| tool(app, TOOLS[2]))?;
            let (_, window) = client.shown("the window", |app| named(app, "channelsWindow"))?;
            assert_eq!(window.size(), Vec2::new(248., 288.));
            let (_, list) = client.shown("the list", |app| named(app, "channels.list_frame"))?;
            assert_eq!(list.size(), Vec2::new(218., 146.));
            assert_eq!(list.min.x - window.min.x, 15.);
            for wanted in FOOTER {
                let (_, button) = client.shown("a footer button", |app| tool(app, wanted))?;
                assert_eq!(button.size(), Vec2::new(43., 20.));
                assert_eq!(window.max.y - button.max.y, 15.);
            }
        }
        Ok(())
    })
}

#[test]
fn the_chat_buttons_say_what_they_do() -> TestResult {
    scenario(|| {
        let mut client = console(SIZES[0])?;
        client.click("the other tab", |app| tab(app, &conversation()))?;
        for (wanted, hint) in [
            (TOOLS[0], "Close this channel (Ctrl+E)"),
            (TOOLS[2], "Open new channel (Ctrl+O)"),
        ] {
            assert_eq!(
                client.tooltip_of("a chat button", |app| tool(app, wanted))?,
                hint
            );
        }
        let mode = node::<With<ChatModeButton>>;
        assert_eq!(
            client.tooltip_of("the chat mode button", mode)?,
            "Disable chat mode, allow to walk using WASD"
        );
        client.click("the chat mode button", mode)?;
        client.wait("the other hint", |app| {
            mode(app)
                .and_then(|button| app.world().get::<crate::bevy_shell::hints::Hint>(button))
                .is_some_and(|hint| hint.0 == "Enable chat mode")
        })
    })
}

#[test]
fn nobody_writes_to_themselves() -> TestResult {
    scenario(|| {
        let mut client = console(SIZES[0])?;
        let link = client.link()?;
        link.party_own_character("Bart");
        let tabs = link.chat_panel().console.channels;
        assert!(!link.chat_open_conversation(" bart "));
        let panel = link.chat_panel();
        assert_eq!(panel.console.channels, tabs);
        assert_eq!(
            panel.feedback.as_deref(),
            Some("You cannot create a private chat channel with yourself.")
        );
        // A line of the own character offers only the copies.
        link.party_own_character("Ally");
        let line = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<(Entity, &EditableText)>()
                .iter(world)
                .find_map(|(entity, text)| {
                    text.value()
                        .to_string()
                        .contains("Mind the stairs.")
                        .then_some(entity)
                })
        };
        client.player_right_click("the own line", line)?;
        assert_eq!(client.menu_rows(), ["Select All", "Copy Message"]);
        Ok(())
    })
}
