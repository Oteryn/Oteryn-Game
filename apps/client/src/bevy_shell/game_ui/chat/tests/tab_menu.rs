//! The menus of a console tab and of a chat line under the right mouse button, as OTClient's
//! `processChannelTabMenu` and `processMessageMenu`.
use super::super::{commands::Tab, *};
use super::batch9_channels::{local, shows, tab};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::clipboard_writer::ClipboardWriter,
    },
    combat_input::PlayCommand,
    play::feature_0007_chat::protocol::{bevy_chat_fixture, edit_chat_fixture},
};
use bevy::text::TextReadWriteMode;
use oteryn_client_runtime::chat_private_channel::PrivateChannelIntent;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::{ChatIntent, ChatLine, ChatRoomSet};

fn heard(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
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
    link.chat_open_conversation("Baker");
    link.chat_console_tab(ConsoleTab::All);
    client.drain();
    Ok(client)
}

fn conversation(name: &str) -> Tab {
    Tab::Channel(ChannelTab::Conversation(name.into()))
}

fn right_click(client: &mut Client, wanted: &Tab) -> TestResult {
    client.player_right_click("the tab", |app| tab(app, wanted))
}

fn line(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &EditableText, &TextReadWriteMode)>()
        .iter(world)
        .find_map(|(entity, row, mode)| {
            (*mode == TextReadWriteMode::ReadOnly
                && row.value().to_string().contains("Mind the stairs."))
            .then_some(entity)
        })
}

#[test]
fn a_tab_offers_its_own_actions_and_close_leaves_the_open_tab_alone() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = heard(size)?;
            right_click(&mut client, &local())?;
            assert_eq!(
                client.menu_rows(),
                [
                    "Mirror This Tab",
                    "-",
                    "Save Messages",
                    "Save Messages As…",
                    "Clear Messages",
                ]
            );
            // The press outside closes the menu before the release.
            client.point_at(Vec2::new(4., 4.))?;
            client.hold(bevy::input::ButtonState::Pressed)?;
            assert!(client.menu_rows().is_empty());
            client.hold(bevy::input::ButtonState::Released)?;

            // Another tab has no log at hand; the right button does not open it.
            right_click(&mut client, &conversation("Baker"))?;
            assert_eq!(
                client.menu_rows(),
                ["Close", "Hide Server Messages", "-", "Mirror This Tab"]
            );
            assert_eq!(client.link()?.chat_panel().console.current, None);
            client.choose("Close")?;
            let console = client.link()?.chat_panel().console;
            assert_eq!(console.current, None);
            assert!(
                !console
                    .channels
                    .contains(&ChannelTab::Conversation("Baker".into()))
            );
            client.wait("the closed tab", |app| {
                tab(app, &conversation("Baker")).is_none()
            })?;

            right_click(&mut client, &conversation("Ally"))?;
            client.choose("Mirror This Tab")?;
            assert_eq!(
                client.link()?.chat_panel().console.mirror_channel,
                Some(ChannelTab::Conversation("Ally".into()))
            );
            right_click(&mut client, &conversation("Ally"))?;
            client.choose("Close Mirrored Tab")?;
            assert_eq!(client.link()?.chat_panel().console.mirror, None);
        }
        Ok(())
    })
}

#[test]
fn an_open_tab_menu_closes_when_the_window_is_resized() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[0])?;
        right_click(&mut client, &local())?;
        assert!(!client.menu_rows().is_empty());
        client.resize(SIZES[1])?;
        assert!(client.menu_rows().is_empty());
        // The keyboard belongs to the chat again.
        client.enter_opens_chat()
    })
}

/// What the menu copied; the clipboard of the system belongs to every program of the machine.
#[derive(Resource, Default)]
struct Copied(String);

#[test]
fn a_line_offers_the_selection_and_the_own_private_channel() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[0])?;
        let world = client.app.world_mut();
        world.remove_resource::<ClipboardWriter>();
        world.init_resource::<Copied>();
        world.add_observer(|copy: On<widgets::CopyText>, mut copied: ResMut<Copied>| {
            copied.0.clone_from(&copy.0)
        });
        client.wait("the line", |app| shows(app, "Mind the stairs."))?;
        client.player_right_click("the line", line)?;
        assert_eq!(
            client.menu_rows(),
            [
                "Message to Ally",
                "Ignore Ally",
                "-",
                "Select All",
                "Copy Message",
                "-",
                "Copy Name",
                "-",
                "Communication Lists",
            ]
        );
        client.choose("Select All")?;
        client.wait("the selection", |app| {
            line(app)
                .and_then(|row| app.world().get::<EditableText>(row))
                .is_some_and(|row| row.editor().selected_text().is_some())
        })?;
        client.player_right_click("the line", line)?;
        client.choose("Copy")?;
        assert!(
            client
                .app
                .world()
                .resource::<Copied>()
                .0
                .contains("Mind the stairs.")
        );
        // Only the owner of a private channel can invite the speaker to it.
        client.outbox.bevy_vip_owned_channel();
        client.player_right_click("the line", line)?;
        assert_eq!(
            client.menu_rows()[..5],
            [
                "Message to Ally",
                "-",
                "Invite to private chat",
                "Exclude from private chat",
                "Ignore Ally",
            ]
        );
        client.choose("Invite to private chat")?;
        client.command("the invitation", |command| match command {
            PlayCommand::ChatPublic(ChatIntent::PrivateChannel(PrivateChannelIntent::Invite {
                name,
            })) => (name == "Ally").then_some(()),
            _ => None,
        })?;
        Ok(())
    })
}

#[test]
fn the_own_private_tab_opens_the_window_that_invites_and_excludes() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[0])?;
        client.outbox.bevy_private_channels_listed(100, 200);
        for id in [100, 200] {
            edit_chat_fixture(client.link()?, |panel| {
                panel.console.open_channel(ChannelTab::Private(id));
            });
        }
        right_click(&mut client, &Tab::Channel(ChannelTab::Private(200)))?;
        assert_eq!(client.menu_rows()[0], "Close");
        client.choose("Close")?;
        right_click(&mut client, &Tab::Channel(ChannelTab::Private(100)))?;
        assert_eq!(
            client.menu_rows()[..4],
            ["Invite player", "Exclude player", "-", "Close"]
        );
        client.choose("Invite player")?;
        client.option_reads("Own channel: 100")
    })
}

/// A component put on again every frame makes the skins and the layout work for nothing.
#[test]
fn a_resting_chat_writes_nothing_to_its_tabs_and_field() -> TestResult {
    scenario(|| {
        let mut client = heard(SIZES[1])?;
        client.wait("the tabs", |app| tab(app, &local()).is_some())?;
        for _ in 0..3 {
            client.app.update();
        }
        let ticks = |app: &mut App| {
            let world = app.world_mut();
            let checked: Vec<Entity> = world
                .query_filtered::<Entity, (With<Control>, With<bevy::ui::Checked>)>()
                .iter(world)
                .collect();
            checked
                .into_iter()
                .filter_map(|entity| {
                    let ticks = world
                        .entity(entity)
                        .get_change_ticks::<bevy::ui::Checked>()?;
                    Some((entity, ticks.changed))
                })
                .collect::<Vec<_>>()
        };
        let before = ticks(&mut client.app);
        assert!(!before.is_empty());
        client.app.update();
        assert_eq!(ticks(&mut client.app), before);
        Ok(())
    })
}
