use super::super::*;
use crate::{
    combat_input::{ChatCompletion, PlayCommand},
    play::{PlayView, play_channel},
};
use bevy::{
    asset::AssetPlugin,
    input::{
        ButtonState, InputPlugin,
        keyboard::{Key, KeyboardInput},
    },
    input_focus::InputDispatchPlugin,
    text::{RemSize, TextPlugin},
    ui_widgets::{TextInput, TextInputPlugin},
    window::WindowPlugin,
};
use oteryn_session::{ChatIntent, ChatRoomSet};
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    Entity,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
);
fn app() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        ChatRoomSet::default(),
        vec![],
    );
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let generation = owner.generation();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        InputPlugin,
        InputDispatchPlugin,
        WindowPlugin::default(),
        TextPlugin,
        TextInputPlugin,
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_resource::<InputFocus>()
    .init_resource::<UiScale>()
    .init_resource::<RemSize>()
    .init_resource::<bevy::picking::events::PointerState>()
    .add_message::<bevy::picking::events::PointerRelease>()
    .insert_non_send(owner)
    .insert_resource(ChatState {
        generation: Some(generation),
        ..default()
    })
    .add_systems(Update, keyboard)
    .add_systems(
        PostUpdate,
        submission::finish.after(bevy::text::EditableTextSystems),
    )
    .add_systems(PostUpdate, bevy::ui::widget::update_editable_text_styles);
    install_history(&mut app);
    crate::bevy_shell::pending_text::install(&mut app);
    let font = app
        .world_mut()
        .resource_mut::<Assets<Font>>()
        .add(Font::from_bytes(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/assets/FiraMono-subset.ttf"
            ))
            .to_vec(),
        ));
    let editor = app
        .world_mut()
        .spawn((
            Field::Message,
            TextInput,
            EditableText::new("hell"),
            source::font(font, false),
            Node::default(),
        ))
        .id();
    app.update();
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(editor, FocusCause::Navigated);
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::TextEnd(false));
    app.update();
    Ok((app, editor, commands))
}
fn key(app: &mut App, code: KeyCode, logical_key: Key, text: Option<&str>) {
    app.world_mut().write_message(KeyboardInput {
        key_code: code,
        logical_key,
        state: ButtonState::Pressed,
        text: text.map(Into::into),
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
}
fn sent(commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>) -> Option<ChatIntent> {
    composer_sent(commands).map(|(intent, _)| intent)
}

fn composer_sent(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Option<(ChatIntent, ChatCompletion)> {
    std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
        _ => None,
    })
}

#[test]
fn last_character_and_enter_in_one_frame_send_the_completed_editor() -> TestResult {
    let (mut app, _editor, mut commands) = app()?;
    key(
        &mut app,
        KeyCode::KeyO,
        Key::Character("o".into()),
        Some("o"),
    );
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    let sent = composer_sent(&mut commands).ok_or("composer send")?;
    assert!(matches!(&sent.0, ChatIntent::Say { text, .. } if text == "hello"));
    super::answer_composer(&app, &sent, oteryn_session::ChatDisposition::Ok)?;
    app.update();
    assert_eq!(
        app.world()
            .resource::<ChatState>()
            .history
            .lines
            .back()
            .map(String::as_str),
        Some("hello")
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn enter_waits_for_async_paste_without_sending_the_old_draft() -> TestResult {
    use std::sync::{Arc, Mutex};
    let (mut app, editor, mut commands) = app()?;
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::SelectAll);
    app.update();
    let pending = Arc::new(Mutex::new(None));
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::clone(
        &pending,
    )));
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "pending clipboard must not send the previous draft"
    );
    *pending.lock().map_err(|_| "clipboard lock")? = Some(Ok("pasted message".to_owned()));
    app.update();
    assert!(
        matches!(sent(&mut commands), Some(ChatIntent::Say { text, .. }) if text == "pasted message")
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
/// The clipboard refuses while Enter waits for it: neither the old line nor a part goes out.
#[test]
fn a_failed_paste_sends_nothing_and_says_so() -> TestResult {
    use std::sync::{Arc, Mutex};
    let (mut app, editor, mut commands) = app()?;
    let pending = Arc::new(Mutex::new(None));
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::clone(
        &pending,
    )));
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    *pending.lock().map_err(|_| "clipboard lock")? =
        Some(Err(bevy::clipboard::ClipboardError::ContentNotAvailable));
    for _ in 0..3 {
        app.update();
    }
    assert!(sent(&mut commands).is_none(), "the old draft was sent");
    let text = app.world().get::<EditableText>(editor).ok_or("editor")?;
    assert_eq!(text.value().to_string(), "hell");
    let feedback = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_panel()
        .feedback;
    assert!(feedback.is_some_and(|text| text.contains("Could not paste")));
    // The next Enter sends the text the player now sees.
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    assert!(matches!(sent(&mut commands), Some(ChatIntent::Say { text, .. }) if text == "hell"));
    Ok(())
}
#[test]
fn enter_waits_for_queued_editor_edits() -> TestResult {
    let (mut app, editor, mut commands) = app()?;
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::Insert("o".into()));
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    assert!(matches!(sent(&mut commands), Some(ChatIntent::Say { text, .. }) if text == "hello"));
    Ok(())
}
#[test]
fn recipient_enter_and_button_wait_for_the_completed_name() -> TestResult {
    for button in [false, true] {
        let (mut app, editor, _commands) = app()?;
        app.world_mut().entity_mut(editor).insert(Field::Recipient);
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_channel_dialog_open();
        app.world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?
            .queue_edit(bevy::text::TextEdit::Insert("o".into()));
        if button {
            let generation = app.world().non_send::<HostOwner>().generation();
            let send = app
                .world_mut()
                .spawn(Control {
                    action: Action::Conversation,
                    generation,
                })
                .observe(widgets::activate)
                .id();
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity: send });
        } else {
            key(&mut app, KeyCode::Enter, Key::Enter, None);
        }
        app.update();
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
                "hello".into()
            ))
        );
    }
    Ok(())
}
#[test]
fn pending_send_cancels_when_destination_or_modal_scope_changes() -> TestResult {
    use std::sync::{Arc, Mutex};
    for scope in 0..3 {
        let (mut app, editor, mut commands) = app()?;
        let pending = Arc::new(Mutex::new(None));
        app.world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?
            .pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::clone(
            &pending,
        )));
        key(&mut app, KeyCode::Enter, Key::Enter, None);
        app.update();
        if scope == 1 {
            app.world_mut().spawn((
                super::super::super::GameModal,
                GlobalZIndex(200),
                Node::default(),
            ));
        } else if scope == 2 {
            app.world_mut().non_send_mut::<HostOwner>().close();
        } else {
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .chat_console_tab(ConsoleTab::Local);
        }
        *pending.lock().map_err(|_| "clipboard lock")? = Some(Ok("later text".into()));
        app.update();
        app.update();
        assert!(
            commands.try_recv().is_err(),
            "a pending submit must not follow a different destination or modal"
        );
        assert!(app.world().resource::<ChatState>().pending.is_none());
    }
    Ok(())
}

#[test]
fn transcript_supports_read_only_selection_and_copy() -> TestResult {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::text::TextReadWriteMode;
    let (mut app, _, _) = app()?;
    app.world_mut()
        .run_system_once(crate::bevy_shell::ui::setup)
        .map_err(|error| format!("{error:?}"))?;
    let root = app.world_mut().spawn(Node::default()).id();
    app.insert_resource(GameRegions {
        vitals: root,
        minimap: root,
        equipment: root,
        containers: root,
        battle: root,
        skills: root,
        vip: root,
        analyzers: root,
        chat: root,
        bars: root,
        world: root,
    });
    app.world_mut()
        .run_system_once(widgets::setup)
        .map_err(|error| format!("{error:?}"))?;
    let entity = app
        .world_mut()
        .query_filtered::<Entity, With<Transcript>>()
        .single(app.world())?;
    assert_eq!(
        app.world().get::<TextReadWriteMode>(entity),
        Some(&TextReadWriteMode::ReadOnly)
    );
    assert!(app.world().get::<TextInput>(entity).is_some());
    assert!(app.world().get::<EditableText>(entity).is_some());
    assert_ne!(app.world().get::<Pickable>(entity), Some(&Pickable::IGNORE));
    crate::bevy_shell::ui::assert_editor_acquires_focus(app.world_mut(), entity);
    Ok(())
}

include!("text_input_interaction.rs");

#[test]
fn link_copy_after_same_frame_selection_requests_confirmation() -> TestResult {
    use bevy::{ecs::system::RunSystemOnce, text::TextEdit};
    let (mut app, editor, _) = app()?;
    app.world_mut()
        .run_system_once(crate::bevy_shell::ui::setup)
        .map_err(|e| format!("{e:?}"))?;
    widgets::copy_link::install(&mut app);
    let mut field = app
        .world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?;
    field.queue_edit(TextEdit::Insert(" https://example.org".into()));
    field.queue_edit(TextEdit::SelectAll);
    field.queue_edit(TextEdit::Copy);
    app.update();
    app.update();
    assert!(app.world().resource::<ChatState>().menu.is_some());
    Ok(())
}

#[test]
fn copy_then_insert_and_enter_wait_for_the_new_draft() -> TestResult {
    use bevy::{ecs::system::RunSystemOnce, text::TextEdit};
    let (mut app, editor, mut commands) = app()?;
    app.world_mut()
        .run_system_once(crate::bevy_shell::ui::setup)
        .map_err(|e| format!("{e:?}"))?;
    widgets::copy_link::install(&mut app);
    let mut text = app
        .world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?;
    text.queue_edit(TextEdit::Copy);
    text.queue_edit(TextEdit::Insert("o".into()));
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    assert!(sent(&mut commands).is_none());
    app.update();
    assert!(matches!(sent(&mut commands), Some(ChatIntent::Say { text, .. }) if text == "hello"));
    Ok(())
}

#[test]
fn lane03_refused_chat_returns_to_the_empty_field_and_stays_in_the_history() -> TestResult {
    let (mut app, editor, mut commands) = app()?;
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    let sent = composer_sent(&mut commands).ok_or("composer send")?;
    assert!(matches!(&sent.0, ChatIntent::Say { text, .. } if text == "hell"));
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        ""
    );
    super::answer_composer(&app, &sent, oteryn_session::ChatDisposition::Rejected)?;
    app.update();
    assert_eq!(
        app.world()
            .get::<EditableText>(editor)
            .ok_or("editor")?
            .value(),
        "hell"
    );
    assert_eq!(app.world().resource::<ChatState>().history.lines, ["hell"]);
    Ok(())
}

#[test]
fn composer_history_uses_its_own_reply_when_a_text_hotkey_also_completes() -> TestResult {
    use crate::play::feature_local_reference_preferences::settings::CustomAction;
    use oteryn_session::{ChatDisposition, ChatOutcome, CommandStatus};

    for (composer_result, hotkey_result, accepted) in [
        (ChatDisposition::Ok, ChatDisposition::Rejected, true),
        (ChatDisposition::Rejected, ChatDisposition::Ok, false),
    ] {
        let (mut app, editor, mut commands) = app()?;
        key(&mut app, KeyCode::Enter, Key::Enter, None);
        app.update();
        let (composer, completion) = composer_sent(&mut commands).ok_or("composer send")?;
        assert!(matches!(&composer, ChatIntent::Say { text, .. } if text == "hell"));
        {
            let owner = app.world().non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("play")?;
            let outcome = |command_id, disposition| ChatOutcome {
                command_id,
                status: CommandStatus::Accepted,
                disposition,
                wait_seconds: 0,
                result_server_sequence: command_id,
            };
            play.link
                .bevy_chat_result(&composer, Some(&completion), &outcome(1, composer_result));
            assert!(play.link.custom_hotkey_action(
                &play.view,
                &CustomAction::Text {
                    text: "hotkey".into(),
                    send: true,
                }
            ));
            let PlayCommand::ChatPublic(hotkey) = commands.try_recv()? else {
                return Err("hotkey send".into());
            };
            assert!(matches!(&hotkey, ChatIntent::Say { text, .. } if text == "hotkey"));
            play.link
                .bevy_chat_result(&hotkey, None, &outcome(2, hotkey_result));
        }
        app.update();
        let draft = app.world().get::<EditableText>(editor).ok_or("editor")?;
        assert_eq!(draft.value(), if accepted { "" } else { "hell" });
        assert_eq!(app.world().resource::<ChatState>().history.lines, ["hell"]);
    }
    Ok(())
}

#[test]
fn text_typed_while_a_send_is_in_flight_stays_as_the_next_draft() -> TestResult {
    // A `*Name*` prefix stays for the next message to the same recipient.
    for (draft, next) in [("hell", "x"), ("*Bryn* hi", "*Bryn* x")] {
        let (mut app, editor, mut commands) = app()?;
        super::super::set_text(
            app.world_mut()
                .get_mut::<EditableText>(editor)
                .as_deref_mut()
                .ok_or("editor")?,
            draft,
        );
        app.update();
        key(&mut app, KeyCode::Enter, Key::Enter, None);
        app.update();
        let sent = composer_sent(&mut commands).ok_or("composer send")?;
        key(
            &mut app,
            KeyCode::KeyX,
            Key::Character("x".into()),
            Some("x"),
        );
        app.update();
        super::answer_composer(&app, &sent, oteryn_session::ChatDisposition::Ok)?;
        app.update();
        let held = app.world().get::<EditableText>(editor).ok_or("editor")?;
        assert_eq!(held.value(), next, "{draft}");
    }
    Ok(())
}

#[test]
fn enter_while_composing_does_not_send() -> TestResult {
    let (mut app, editor, mut commands) = app()?;
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::ImeSetCompose {
            value: "ni".into(),
            cursor: None,
        });
    app.update();
    let composing = app.world().get::<EditableText>(editor).ok_or("editor")?;
    assert!(composing.is_composing());
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    app.world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?
        .queue_edit(bevy::text::TextEdit::ImeCommit { value: "ni".into() });
    app.update();
    app.update();
    assert!(sent(&mut commands).is_none());
    Ok(())
}
/// The Server Log takes no text: the line is said aloud in the chosen voice, once.
#[test]
fn a_whisper_from_the_server_log_is_whispered_once() -> TestResult {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab, Mode};
    let (mut app, _editor, mut commands) = app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
    app.world_mut().resource_mut::<ChatState>().mode = Mode::Whisper;
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    app.update();
    let sent = sent(&mut commands).ok_or("speech")?;
    assert!(
        matches!(
            &sent,
            ChatIntent::Say { mode: oteryn_session::ChatSpeechMode::Whisper, text } if text == "hell"
        ),
        "{sent:?}"
    );
    assert_eq!(app.world().resource::<ChatState>().mode, Mode::Say);
    Ok(())
}

/// The field refuses a text that is too long for it and keeps the line as it was: one that the
/// paste should have replaced, and one that it should have followed with the same text again.
#[test]
fn a_paste_that_is_too_long_does_not_send_the_old_draft() -> TestResult {
    let long = "x".repeat(128);
    for (draft, select, pasted) in [
        ("hell", true, "x".repeat(256)),
        (long.as_str(), false, long.clone()),
    ] {
        let (mut app, editor, mut commands) = app()?;
        {
            let mut text = app
                .world_mut()
                .get_mut::<EditableText>(editor)
                .ok_or("editor")?;
            text.editor_mut().set_text(draft);
            text.max_characters = Some(255);
            text.queue_edit(if select {
                bevy::text::TextEdit::SelectAll
            } else {
                bevy::text::TextEdit::TextEnd(false)
            });
        }
        app.update();
        app.world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?
            .pending_paste = Some(bevy::clipboard::ClipboardRead::Ready(Ok(pasted)));
        key(&mut app, KeyCode::Enter, Key::Enter, None);
        for _ in 0..3 {
            app.update();
        }
        assert!(sent(&mut commands).is_none(), "the old draft was sent");
        let text = app.world().get::<EditableText>(editor).ok_or("editor")?;
        assert_eq!(text.value().to_string(), draft);
        let owner = app.world().non_send::<HostOwner>();
        let feedback = owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .feedback;
        assert!(feedback.is_some_and(|text| text.contains("Could not paste")));
    }
    Ok(())
}

/// Ctrl+V twice in one slow frame: the field has room for the first paste only. The clipboard of
/// a machine without a screen refuses both.
#[test]
fn a_second_paste_that_is_refused_in_one_frame_sends_nothing() -> TestResult {
    use bevy::text::TextEdit;
    let (mut app, editor, mut commands) = app()?;
    {
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?;
        text.editor_mut().set_text(&"x".repeat(100));
        text.max_characters = Some(255);
        for edit in [
            TextEdit::SelectAll,
            TextEdit::Copy,
            TextEdit::TextEnd(false),
            TextEdit::Paste,
            TextEdit::Paste,
        ] {
            text.queue_edit(edit);
        }
    }
    key(&mut app, KeyCode::Enter, Key::Enter, None);
    for _ in 0..3 {
        app.update();
    }
    assert!(
        sent(&mut commands).is_none(),
        "a text without the paste was sent"
    );
    let owner = app.world().non_send::<HostOwner>();
    let feedback = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_panel()
        .feedback;
    assert!(feedback.is_some_and(|text| text.contains("Could not paste")));
    Ok(())
}

/// Typing in the frame of a paste does not hide whether the field took it: a refused text that
/// the line already has, and a taken one that loses its last letter again.
#[test]
fn a_paste_with_other_edits_in_its_frame_is_judged_by_itself() -> TestResult {
    use bevy::text::TextEdit;
    let long = "x".repeat(128);
    for (draft, pasted, edit, expected) in [
        (
            long.as_str(),
            long.as_str(),
            TextEdit::Insert("y".into()),
            None,
        ),
        ("hell", "o you", TextEdit::Backspace, Some("hello yo")),
    ] {
        let (mut app, editor, mut commands) = app()?;
        {
            let mut text = app
                .world_mut()
                .get_mut::<EditableText>(editor)
                .ok_or("editor")?;
            text.editor_mut().set_text(draft);
            text.max_characters = Some(255);
            text.queue_edit(TextEdit::TextEnd(false));
        }
        app.update();
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?;
        text.pending_paste = Some(bevy::clipboard::ClipboardRead::Ready(Ok(pasted.into())));
        text.queue_edit(edit);
        key(&mut app, KeyCode::Enter, Key::Enter, None);
        for _ in 0..3 {
            app.update();
        }
        let said = sent(&mut commands).and_then(|intent| match intent {
            ChatIntent::Say { text, .. } => Some(text),
            _ => None,
        });
        assert_eq!(said.as_deref(), expected);
    }
    Ok(())
}
