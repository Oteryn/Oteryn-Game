use super::commands::{Tab, select, submit};
use crate::{
    combat_input::{ChatCompletion, PlayCommand},
    play::play_channel,
};
use oteryn_client_ui::chat::{ChannelTab, ConsoleTab, Mode};
use oteryn_session::{ChatIntent, ChatRoom, ChatRoomSet, ChatSpeechMode};

#[test]
fn composer_sends_once_through_the_real_session_owner() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    assert!(submit(&link, 7, 7, Mode::Whisper, "hello", 0).is_some());
    let sent = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::ChatComposer(intent, _) => Some(intent),
            _ => None,
        })
        .ok_or("no chat command")?;
    assert_eq!(
        sent,
        ChatIntent::Say {
            mode: ChatSpeechMode::Whisper,
            text: "hello".into()
        }
    );
    assert!(submit(&link, 7, 7, Mode::Say, "duplicate", 0).is_none());
    assert!(commands.try_recv().is_err());
    assert!(
        link.chat_panel().lines.is_empty(),
        "outgoing text is never faked into server history"
    );
    Ok(())
}

#[test]
fn composer_rejects_old_session_and_preserves_rejected_draft() {
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    link.chat_text("current session draft".into());
    assert!(submit(&link, 1, 2, Mode::Say, "old session", 0).is_none());
    assert_eq!(link.chat_panel().text, "current session draft");
    assert!(commands.try_recv().is_err());
    assert!(submit(&link, 2, 2, Mode::Say, " ", 0).is_none());
    assert_eq!(link.chat_panel().text, " ");
    assert!(link.chat_panel().feedback.is_some());
}

#[test]
fn selected_channel_controls_the_real_command_destination() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::Help);
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(&outbox, rooms, Vec::new());
    select(&link, &Tab::Channel(ChannelTab::Room(ChatRoom::Help)));
    assert!(submit(&link, 3, 3, Mode::Say, "help message", 0).is_some());
    let sent = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::ChatComposer(intent, _) => Some(intent),
            _ => None,
        })
        .ok_or("no room message")?;
    assert_eq!(
        sent,
        ChatIntent::Room {
            room: ChatRoom::Help,
            text: "help message".into()
        }
    );
    select(&link, &Tab::Fixed(ConsoleTab::Local));
    assert_eq!(link.chat_panel().console.current, None);
    assert_eq!(link.chat_panel().console.tab, ConsoleTab::Local);
    Ok(())
}

/// Presses Enter once through the chat keyboard owner; Tibia Global has no Send button.
fn enter(app: &mut bevy::prelude::App) -> Result<(), Box<dyn std::error::Error>> {
    use bevy::{
        ecs::system::RunSystemOnce,
        input::{
            ButtonState,
            keyboard::{Key, KeyboardInput},
        },
        prelude::*,
    };
    if !app.world().contains_resource::<Messages<KeyboardInput>>() {
        app.add_message::<KeyboardInput>();
    }
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::Enter,
        logical_key: Key::Enter,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.world_mut()
        .run_system_once(super::keyboard)
        .map_err(|error| format!("chat keyboard: {error:?}"))?;
    Ok(())
}

fn answer_composer(
    app: &bevy::prelude::App,
    sent: &(ChatIntent, ChatCompletion),
    disposition: oteryn_session::ChatDisposition,
) -> Result<(), Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<super::HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.bevy_chat_result(
        &sent.0,
        Some(&sent.1),
        &oteryn_session::ChatOutcome {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            disposition,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );
    Ok(())
}

#[test]
fn enter_sends_the_visible_editor_through_the_existing_owner()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{ChatState, Field, HostOwner};
    use bevy::{prelude::*, text::EditableText};
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let generation = host.generation();
    let mut app = App::new();
    app.init_resource::<bevy::input_focus::InputFocus>()
        .insert_non_send(host)
        .insert_resource(ChatState {
            generation: Some(generation),
            ..Default::default()
        });
    let editor = app
        .world_mut()
        .spawn((Field::Message, EditableText::new("visible typed message")))
        .id();
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(editor, bevy::input_focus::FocusCause::Navigated);
    enter(&mut app)?;
    let sent = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
            _ => None,
        })
        .ok_or("Activate did not reach session command")?;
    assert!(matches!(&sent.0, ChatIntent::Say { text, .. } if text == "visible typed message"));
    answer_composer(&app, &sent, oteryn_session::ChatDisposition::Ok)?;
    use bevy::ecs::system::RunSystemOnce;
    app.world_mut()
        .run_system_once(super::submission::finish_history)
        .map_err(|error| format!("chat result projection: {error:?}"))?;

    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        ""
    );
    assert_eq!(
        app.world()
            .resource::<bevy::input_focus::InputFocus>()
            .get(),
        Some(editor)
    );
    // Replace the session, so the old session's pending command cannot hide a missing fence.
    let (next_link, mut next_commands, next_outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &next_outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = next_link;
    super::set_text(
        app.world_mut()
            .get_mut::<EditableText>(editor)
            .as_deref_mut()
            .ok_or("editor")?,
        "stale draft",
    );
    app.world_mut().resource_mut::<ChatState>().generation = Some(generation.saturating_add(1));
    enter(&mut app)?;
    assert!(
        next_commands.try_recv().is_err(),
        "stale visible controls must not send"
    );
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        "stale draft"
    );
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .text
            .is_empty()
    );
    Ok(())
}

#[test]
fn native_composer_mode_button_cycles_the_existing_console_owner()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{Action, ChatModeButton, ChatState, Control, Field, HostOwner, widgets};
    use bevy::{input_focus::InputFocus, prelude::*, text::EditableText, ui_widgets::Activate};
    use oteryn_client_ui::chat::ComposerMode;
    let (link, _commands, _outbox) = play_channel();
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let generation = host.generation();
    let mut app = App::new();
    app.init_resource::<InputFocus>()
        .insert_non_send(host)
        .insert_resource(ChatState {
            generation: Some(generation),
            ..default()
        });
    let editor = app
        .world_mut()
        .spawn((Field::Message, EditableText::new("unsent draft")))
        .id();
    let button = app
        .world_mut()
        .spawn((
            ChatModeButton,
            Control {
                action: Action::ComposerMode,
                generation,
            },
        ))
        .observe(widgets::activate)
        .id();
    let mode = |app: &App| -> Result<ComposerMode, Box<dyn std::error::Error>> {
        Ok(app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .console
            .mode)
    };
    // The button cycles Chat On, Chat Auto, Chat Off; Auto leaves the keys with the game
    // until the player clicks into the input.
    for (expected, focused) in [
        (ComposerMode::Auto, None),
        (ComposerMode::Off, None),
        (ComposerMode::On, Some(editor)),
    ] {
        app.world_mut().trigger(Activate { entity: button });
        assert_eq!(mode(&app)?, expected);
        assert_eq!(app.world().resource::<InputFocus>().get(), focused);
    }
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        "unsent draft"
    );
    Ok(())
}

#[test]
fn foreground_game_modal_blocks_background_chat_enter() -> Result<(), Box<dyn std::error::Error>> {
    use super::{ChatState, Field, HostOwner};
    use bevy::{input_focus::InputFocus, prelude::*, text::EditableText};
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let generation = host.generation();
    let mut app = App::new();
    app.init_resource::<InputFocus>()
        .insert_non_send(host)
        .insert_resource(ChatState {
            generation: Some(generation),
            ..default()
        });
    app.world_mut().spawn((
        crate::bevy_shell::game_ui::GameModal,
        GlobalZIndex(200),
        Node::default(),
    ));
    let editor = app
        .world_mut()
        .spawn((
            Field::Message,
            EditableText::new("must not send behind modal"),
        ))
        .id();
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(editor, bevy::input_focus::FocusCause::Navigated);
    enter(&mut app)?;
    assert!(commands.try_recv().is_err());
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .pending
    );
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        "must not send behind modal"
    );
    Ok(())
}

#[test]
fn foreground_game_modal_blocks_enter_from_previous_composer_focus()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{ChatState, Field, HostOwner, keyboard};
    use bevy::{
        input::keyboard::{Key, KeyboardInput},
        input_focus::{FocusCause, InputFocus},
        prelude::*,
        text::EditableText,
    };
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let generation = host.generation();
    let mut app = App::new();
    app.init_resource::<InputFocus>()
        .add_message::<KeyboardInput>()
        .insert_non_send(host)
        .insert_resource(ChatState {
            generation: Some(generation),
            ..default()
        })
        .add_systems(Update, keyboard);
    let editor = app
        .world_mut()
        .spawn((Field::Message, EditableText::new("must not send on Enter")))
        .id();
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(editor, FocusCause::Navigated);
    app.world_mut().spawn((
        crate::bevy_shell::game_ui::GameModal,
        GlobalZIndex(200),
        Node::default(),
    ));
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::Enter,
        logical_key: Key::Enter,
        state: bevy::input::ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
    assert!(commands.try_recv().is_err());
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .pending
    );
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        "must not send on Enter"
    );
    Ok(())
}

mod text_input;

#[test]
fn chat_input_sends_typing() -> Result<(), Box<dyn std::error::Error>> {
    use super::{Field, HostOwner, install};
    use bevy::asset::AssetPlugin;
    use bevy::{
        input_focus::{FocusCause, InputFocus},
        prelude::*,
        text::EditableText,
    };
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    crate::play::feature_0233_player_typing::protocol::bevy_typing_fixture(&outbox);
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(host)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, super::super::setup).chain(),
        )
        .add_message::<bevy::input::keyboard::KeyboardInput>();
    install(&mut app);
    app.update();
    app.world_mut()
        .query_filtered::<&mut Node, With<super::super::GameRoot>>()
        .single_mut(app.world_mut())?
        .display = Display::Flex;
    let editor = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
        .ok_or("chat message field")?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(editor, FocusCause::Navigated);
    app.update();
    assert!(commands.try_recv().is_err());
    for (text, expected) in [
        ("hello", Some(true)),
        ("hello again", None),
        ("", Some(false)),
    ] {
        app.world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?
            .editor_mut()
            .set_text(text);
        app.update();
        if let Some(typing) = expected {
            let PlayCommand::PlayerTyping(command) = commands
                .try_recv()
                .map_err(|error| format!("typing {typing} command missing: {error}"))?
            else {
                return Err("expected the composer typing command".into());
            };
            assert_eq!(command.typing, typing);
            crate::play::feature_0233_player_typing::protocol::bevy_typing_result(
                &outbox,
                command,
                oteryn_session::CommandStatus::Accepted,
            );
            app.update();
            let expected = if typing {
                "Typing started"
            } else {
                "Typing stopped"
            };
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|text| text.0 == expected),
                "missing {expected}"
            );
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn message_menu_mirrors_the_selected_tab_read_only_and_closes_it()
-> Result<(), Box<dyn std::error::Error>> {
    use super::*;
    use bevy::{
        asset::AssetPlugin,
        picking::{
            backend::HitData,
            events::Pointer,
            pointer::{Location, PointerButton, PointerId},
        },
        text::TextReadWriteMode,
        ui_widgets::Activate,
    };
    let (link, _, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        vec![oteryn_session::ChatLine::Private {
            speaker_name: "Sender".into(),
            text: "select this message".into(),
        }],
    );
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(owner)
        .init_resource::<InputFocus>()
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, super::super::setup).chain(),
        );
    app.add_message::<bevy::input::keyboard::KeyboardInput>();
    install(&mut app);
    app.update();
    app.world_mut()
        .query_filtered::<&mut Node, With<super::super::GameRoot>>()
        .single_mut(app.world_mut())?
        .display = Display::Flex;
    let action = |app: &mut App, label: &str| -> Result<(), Box<dyn std::error::Error>> {
        let row = app
            .world_mut()
            .query::<(Entity, &EditableText, &TextReadWriteMode)>()
            .iter(app.world())
            .find_map(|(entity, text, mode)| {
                (text.value().to_string().contains("select this message")
                    && *mode == TextReadWriteMode::ReadOnly)
                    .then_some(entity)
            })
            .ok_or("selectable message row missing")?;
        app.world_mut().trigger(PointerClick {
            entity: row,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 100,
                        height: 100,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        let entity = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
            .ok_or("message menu action missing")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    };
    let pane = |app: &mut App| -> Result<(Display, String), Box<dyn std::error::Error>> {
        let display = app
            .world_mut()
            .query_filtered::<&Node, With<MirrorPane>>()
            .single(app.world())?
            .display;
        let text = app
            .world_mut()
            .query_filtered::<&Text, With<MirrorText>>()
            .single(app.world())?
            .0
            .clone();
        Ok((display, text))
    };
    assert_eq!(pane(&mut app)?.0, Display::None);
    action(&mut app, "Mirror This Tab")?;
    let (display, text) = pane(&mut app)?;
    assert_eq!(display, Display::Flex);
    assert!(text.contains("select this message"));
    {
        let owner = app.world().non_send::<HostOwner>();
        let panel = owner.play.as_ref().ok_or("play")?.link.chat_panel();
        assert_eq!(panel.console.mirror, Some(panel.console.tab));
        assert_eq!(
            oteryn_client_ui::chat::mirror_text(&panel).as_deref(),
            Some(text.as_str())
        );
    }
    action(&mut app, "Close Mirrored Tab")?;
    assert_eq!(pane(&mut app)?, (Display::None, String::new()));
    Ok(())
}

fn message_menu_fixture() -> Result<bevy::prelude::App, Box<dyn std::error::Error>> {
    use super::*;
    use bevy::asset::AssetPlugin;
    let (link, _, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        vec![oteryn_session::ChatLine::Private {
            speaker_name: "Sender".into(),
            text: "select this message".into(),
        }],
    );
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        bevy::text::TextPlugin,
    ))
    .init_asset::<Image>()
    .insert_non_send(owner)
    .init_resource::<InputFocus>()
    .add_systems(
        Startup,
        (crate::bevy_shell::ui::setup, super::super::setup).chain(),
    );
    app.add_message::<bevy::input::keyboard::KeyboardInput>();
    install(&mut app);
    app.update();
    app.world_mut()
        .query_filtered::<&mut Node, With<super::super::GameRoot>>()
        .single_mut(app.world_mut())?
        .display = Display::Flex;
    Ok(app)
}

#[test]
fn transcript_rows_are_selectable_and_offer_sender_actions()
-> Result<(), Box<dyn std::error::Error>> {
    use super::*;
    use bevy::{
        picking::{
            backend::HitData,
            events::Pointer,
            pointer::{Location, PointerButton, PointerId},
        },
        text::TextReadWriteMode,
        ui_widgets::Activate,
    };
    let mut app = message_menu_fixture()?;
    app.insert_resource(UiScale(1.5));
    let action = |app: &mut App, label: &str| -> Result<(), Box<dyn std::error::Error>> {
        let row = app
            .world_mut()
            .query::<(Entity, &EditableText, &TextReadWriteMode)>()
            .iter(app.world())
            .find_map(|(entity, text, mode)| {
                (text.value().to_string().contains("select this message")
                    && *mode == TextReadWriteMode::ReadOnly)
                    .then_some(entity)
            })
            .ok_or("selectable message row missing")?;
        app.world_mut().trigger(PointerClick {
            entity: row,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 1000,
                        height: 600,
                    },
                    position: Vec2::new(200., 100.),
                },
            ),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        let parent = app.world_mut().query_filtered::<&ChildOf, With<crate::bevy_shell::gameplay_dialogs::popup::PopupEntry>>().iter(app.world()).next().ok_or("popup entry")?.parent();
        crate::bevy_shell::game_ui::hud_panes::context_menu::assert_anchor(
            app.world(),
            parent,
            Vec2::new(200. / 1.5, 100. / 1.5),
        );
        let entity = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
            .ok_or("message menu action missing")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    };
    action(&mut app, "Communication Lists")?;
    action(&mut app, "Message to Sender")?;
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .console
            .current,
        Some(oteryn_client_ui::chat::ChannelTab::Conversation(
            "Sender".into()
        ))
    );
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    let lists = crate::play::FeatureForm::all()
        .iter()
        .map(|form| link.feature_form_view(*form))
        .find(|view| view.title == "Communication lists")
        .ok_or("communication lists form missing")?;
    assert!(lists.open);
    assert_eq!(lists.fields, vec!["Sender".to_owned()]);
    Ok(())
}

#[test]
fn speech_colors_survive_message_projection() -> Result<(), Box<dyn std::error::Error>> {
    use super::*;
    use bevy::asset::AssetPlugin;
    let panel = oteryn_client_ui::chat::ChatPanel {
        selected: true,
        open: true,
        lines: vec![
            oteryn_session::ChatLine::Private {
                speaker_name: "Sender".into(),
                text: "private-color".into(),
            },
            oteryn_session::ChatLine::Room {
                room: oteryn_session::ChatRoom::Help,
                speaker_name: "Helper".into(),
                text: "room-color".into(),
            },
        ],
        ..default()
    };
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.add_systems(
        Startup,
        (move |mut commands: Commands, skins: Res<Skins>| {
            for row in widgets::transcript_rows(&panel) {
                widgets::message_row(&mut commands, &skins, 1, &row);
            }
        })
        .after(crate::bevy_shell::ui::setup),
    );
    app.update();
    let color = |app: &mut App, marker: &str| -> Result<Color, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(&EditableText, &TextColor)>()
            .iter(app.world())
            .find_map(|(text, color)| text.value().to_string().contains(marker).then_some(color.0))
            .ok_or_else(|| "message color missing".into())
    };
    let private = color(&mut app, "private-color")?;
    let room = color(&mut app, "room-color")?;
    assert_ne!(private, room);
    Ok(())
}

#[test]
fn console_font_size_option_sizes_the_transcript_rows() -> Result<(), Box<dyn std::error::Error>> {
    use super::*;
    use bevy::asset::AssetPlugin;
    let (link, _commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        Vec::new(),
    );
    let mut settings = crate::play::SettingsState::new(None);
    let mut preferences = settings.preferences.clone();
    preferences.console_font_px = 20;
    settings.apply(preferences);
    settings.sync_local_preferences(&link);
    let panel = link.chat_panel();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.add_systems(
        Startup,
        (move |mut commands: Commands, skins: Res<Skins>| {
            for row in widgets::transcript_rows(&panel) {
                widgets::message_row(&mut commands, &skins, 1, &row);
            }
        })
        .after(crate::bevy_shell::ui::setup),
    );
    app.update();
    let sizes = app
        .world_mut()
        .query_filtered::<&bevy::text::TextFont, With<Transcript>>()
        .iter(app.world())
        .map(|font| font.font_size)
        .collect::<Vec<_>>();
    assert!(!sizes.is_empty());
    assert!(
        sizes
            .iter()
            .all(|size| *size == bevy::text::FontSize::Px(20.))
    );
    Ok(())
}

#[test]
fn private_channel_reentry_deduplicates_membership_and_replayed_message()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-183
    use oteryn_session::ChatLine;
    let (link, _commands, outbox) = play_channel();
    let room = ChatRoom::World;
    let mut rooms = ChatRoomSet::default();
    rooms.insert(room);
    let line = ChatLine::Room {
        room,
        speaker_name: "Audit".into(),
        text: "replayed once".into(),
    };
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(&outbox, rooms, vec![line.clone()]);
    // Lost acknowledgement and disconnect are represented by a fresh authoritative re-entry
    // snapshot followed by the server replaying the retained line.
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(&outbox, rooms, vec![line]);
    let panel = link.chat_panel();
    assert_eq!(
        panel
            .lines
            .iter()
            .filter(|line| matches!(line, ChatLine::Room { text, .. } if text == "replayed once"))
            .count(),
        1
    );
    assert_eq!(
        panel
            .console
            .channels
            .iter()
            .filter(|tab| matches!(tab, ChannelTab::Room(r) if r == &room))
            .count(),
        1
    );
    Ok(())
}

#[path = "tests/export.rs"]
mod export;

#[test]
fn native_refusal_empty_chat_reply_reaches_the_composer()
-> std::result::Result<(), crate::bevy_shell::game_ui::refusal_tests::Error> {
    use super::super::refusal_tests::{Error, play, run, wait_for};
    use oteryn_session::{CommandStatus, test_support::wire::chat};
    run(|| {
        oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
            let (link, commands, outbox) = play_channel();
            let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
            let request = chat::encode_chat_intent(&ChatIntent::Say {
                mode: ChatSpeechMode::Whisper,
                text: "hello".into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            let peer = play(
                commands,
                outbox,
                &[7],
                None,
                &[(12, 1, &rooms)],
                vec![(13, request, CommandStatus::Rejected, vec![])],
            )
            .await?;
            wait_for(|| link.chat_panel().selected).await?;
            let send = submit(&link, 7, 7, Mode::Whisper, "hello", 0).ok_or("composer send")?;
            let _transport = peer.await??;
            wait_for(|| {
                send.completion.accepted().is_some()
                    || matches!(link.poll(), Some(crate::play::PlayEvent::Ended(_)))
            })
            .await?;
            assert_eq!(send.completion.accepted(), Some(false));
            let panel = link.chat_panel();
            assert!(panel.selected);
            assert_eq!(
                panel.feedback.as_deref(),
                Some("The server rejected the chat command")
            );
            Ok::<(), Error>(())
        })?
    })
}

fn chat_link(
    app: &bevy::prelude::App,
) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<super::HostOwner>();
    Ok(&owner.play.as_ref().ok_or("play")?.link)
}

#[test]
fn a_queued_enter_never_sends_the_draft_of_a_channel_the_server_ended()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{Field, HostOwner, set_text};
    use crate::play::feature_0007_chat::protocol::bevy_chat_fixture;
    use bevy::{prelude::*, text::EditableText, text::TextEdit};
    let mut app = message_menu_fixture()?;
    let (link, mut commands, outbox) = play_channel();
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::Help);
    let help = Tab::Channel(ChannelTab::Room(ChatRoom::Help));
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    let mut sent = || {
        std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            PlayCommand::ChatComposer(intent, _) => Some(intent),
            _ => None,
        })
    };
    let editor = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
        .ok_or("message editor")?;
    // With an edit still queued, Enter waits for the text engine and sends later in the frame.
    for editing in [false, true] {
        bevy_chat_fixture(&outbox, rooms, Vec::new());
        select(chat_link(&app)?, &help);
        app.update();
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?;
        set_text(&mut text, "for Help only");
        app.update();
        if editing {
            app.world_mut()
                .get_mut::<EditableText>(editor)
                .ok_or("editor")?
                .queue_edit(TextEdit::Insert("!".into()));
        }
        app.world_mut()
            .resource_mut::<bevy::input_focus::InputFocus>()
            .set(editor, bevy::input_focus::FocusCause::Navigated);
        if editing {
            enter(&mut app)?;
        }
        bevy_chat_fixture(&outbox, ChatRoomSet::default(), Vec::new());
        assert_eq!(chat_link(&app)?.chat_panel().console.current, None);
        enter(&mut app)?;
        app.update();
        app.update();
        assert_eq!(sent(), None, "editing: {editing}");
        let text = app.world().get::<EditableText>(editor).ok_or("editor")?;
        assert_eq!(text.value(), "", "editing: {editing}");
        assert_eq!(chat_link(&app)?.chat_panel().text, "");
    }
    // The next message is the player's own.
    let mut text = app
        .world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?;
    set_text(&mut text, "hello all");
    app.update();
    enter(&mut app)?;
    app.update();
    assert!(matches!(sent(), Some(ChatIntent::Say { text, .. }) if text == "hello all"));
    Ok(())
}
