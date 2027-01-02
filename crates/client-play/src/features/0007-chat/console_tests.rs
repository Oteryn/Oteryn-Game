use crate::play::play_channel;
use oteryn_client_ui::chat::{ConsoleDisplay, panel_text};
use oteryn_session::{ChatLine, ChatRoomSet, CommandStatus, GatedCommandResult};
#[test]
fn console_controls_reach_received_lines_and_current_server_levels()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_state(
        ChatRoomSet::default(),
        vec![ChatLine::Private {
            speaker_name: "Bryn".into(),
            text: "Hello".into(),
        }],
    );
    link.console_display(ConsoleDisplay {
        font_px: 20,
        time: true,
        seconds: true,
        levels: true,
    })?;
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("metadata command".into());
    };
    assert_eq!((command.capability, command.kind), (7, 6117));
    assert_eq!(
        oteryn_client_runtime::chat::console::decode_names(&command.payload),
        Some(vec!["Bryn".into()])
    );
    outbox.console_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: oteryn_client_runtime::chat::console::encode_levels(&[Some(42)])
            .ok_or("encode")?,
    });
    let panel = link.chat_panel();
    assert_eq!(panel.console.display.font_px, 20);
    let text = panel_text(&panel);
    assert!(text.contains("Bryn [42]: Hello"));
    assert!(
        text.lines()
            .any(|line| line.as_bytes().get(2) == Some(&b':')
                && line.as_bytes().get(5) == Some(&b':')
                && line.as_bytes().get(8) == Some(&b' '))
    );
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let open = NormalizedInputEvent::Key {
        code: KeyCode::new(6)?,
        state: ButtonState::Pressed,
        repeat: false,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
    };
    assert!(link.chat_input(&[open]));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Feature(command) if command.kind == 6117)
    );
    outbox.console_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: Vec::new(),
    });
    assert!(panel_text(&link.chat_panel()).contains("Bryn: Hello"));
    link.console_display(ConsoleDisplay::default())?;
    assert!(panel_text(&link.chat_panel()).contains("Bryn: Hello"));
    assert!(
        link.console_display(ConsoleDisplay {
            font_px: 200,
            ..Default::default()
        })
        .is_err()
    );
    Ok(())
}

#[test]
fn chat_channels_help_tab_opens_sends_and_closes_through_the_session_callers()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_session::{ChatIntent, ChatRoom};
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, Some((ChatRoomSet::default(), Vec::new())));

    // OpenHelpChannel asks the server; the tab appears once the room is reported open.
    link.chat_open_help();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ChatPublic(ChatIntent::OpenRoom(ChatRoom::Help))
    ));
    assert_eq!(link.chat_panel().console.current, None);
    let mut open = ChatRoomSet::default();
    open.insert(ChatRoom::Help);
    outbox.chat_public_result(
        &ChatIntent::OpenRoom(ChatRoom::Help),
        &oteryn_session::ChatOutcome {
            command_id: 1,
            status: CommandStatus::Accepted,
            disposition: oteryn_session::ChatDisposition::Ok,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );
    outbox.chat_public_state(open, Vec::new());
    assert_eq!(
        link.chat_panel().console.current,
        Some(ChannelTab::Room(ChatRoom::Help))
    );

    // The console composer now speaks into Help.
    link.chat_text("hello help".into());
    link.chat_request(oteryn_client_ui::chat::Mode::Say, "");
    // Typing indicators may precede the chat command; only the chat command is asserted.
    let sent = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::ChatPublic(intent) => Some(intent),
            _ => None,
        })
        .ok_or("no chat command")?;
    assert_eq!(
        sent,
        ChatIntent::Room {
            room: ChatRoom::Help,
            text: "hello help".into()
        }
    );

    // CloseCurrentChannel leaves the room; the tab goes when the server reports it closed.
    link.chat_close_current();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ChatPublic(ChatIntent::CloseRoom(ChatRoom::Help))
    ));
    outbox.chat_public_state(ChatRoomSet::default(), Vec::new());
    assert_eq!(link.chat_panel().console.current, None);
    assert_eq!(link.chat_panel().console.tab_count(), 1);
    Ok(())
}

#[test]
fn chat_channels_private_message_tab_cycles_and_closes_locally()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::ChannelTab;
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    assert!(link.chat_open_conversation("Bryn"));
    assert_eq!(
        link.chat_panel().console.current,
        Some(ChannelTab::Conversation("Bryn".into()))
    );
    link.chat_channel_cycle(true);
    assert_eq!(link.chat_panel().console.current, None);
    link.chat_channel_cycle(false);
    link.chat_close_current();
    assert!(link.chat_panel().console.channels.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn channel_management_results_preserve_composer_and_submitted_channel()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::mailbox::lock;
    use oteryn_client_runtime::chat_private_channel::PrivateChannelIntent as Private;
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_session::ChatIntent;
    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    let outcome = oteryn_session::ChatOutcome {
        command_id: 1,
        status: CommandStatus::Accepted,
        disposition: oteryn_session::ChatDisposition::Ok,
        wait_seconds: 0,
        result_server_sequence: 1,
    };
    for join in [true, false] {
        {
            let mut m = lock(&link.mailbox);
            m.chat.pending = true;
            m.chat.text = "pending composer".into();
            m.chat_private.channel = Some(22);
            m.chat_private.pending_intent = Some(if join {
                oteryn_client_ui::chat_private_channel::Intent::Join
            } else {
                oteryn_client_ui::chat_private_channel::Intent::Leave
            });
        }
        let intent = ChatIntent::PrivateChannel(if join {
            Private::Join { channel_id: 11 }
        } else {
            Private::Leave { channel_id: 11 }
        });
        outbox.chat_result(&intent, &outcome);
        let panel = link.chat_panel();
        assert_eq!(
            panel.console.channels.contains(&ChannelTab::Private(11)),
            join
        );
        assert!(!panel.console.channels.contains(&ChannelTab::Private(22)));
        assert!(panel.pending);
        assert_eq!(panel.text, "pending composer");
    }
    outbox.chat_result(
        &ChatIntent::OpenRoom(oteryn_session::ChatRoom::Help),
        &outcome,
    );
    assert!(link.chat_panel().pending);
    outbox.chat_result(
        &ChatIntent::Room {
            room: oteryn_session::ChatRoom::Help,
            text: "pending composer".into(),
        },
        &outcome,
    );
    assert!(!link.chat_panel().pending);
    crate::play::mailbox::lock(&link.mailbox).chat.pending = true;
    outbox.chat_result(
        &ChatIntent::PrivateChannel(Private::Say {
            channel_id: 11,
            text: "pending composer".into(),
        }),
        &outcome,
    );
    assert!(!link.chat_panel().pending);
    Ok(())
}

#[test]
fn legacy_help_opens_and_closes_without_public_channels_capability()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_session::{ChatIntent, ChatRoom};
    for room in [
        ChatRoom::World,
        ChatRoom::English,
        ChatRoom::Help,
        ChatRoom::Advertising,
    ] {
        let (link, mut commands, outbox) = play_channel();
        outbox.chat_initialize(true);
        outbox.chat_public_initialize(false, None);
        if room == ChatRoom::Help {
            link.chat_open_help();
        } else {
            link.chat_open_entry(&oteryn_client_ui::chat::ChannelEntry::Room(room));
        }
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::ChatPublic(ChatIntent::OpenRoom(room))
        );
        let mut rooms = ChatRoomSet::default();
        rooms.insert(room);
        outbox.chat_result(
            &ChatIntent::OpenRoom(room),
            &oteryn_session::ChatOutcome {
                command_id: 1,
                status: CommandStatus::Accepted,
                disposition: oteryn_session::ChatDisposition::Ok,
                wait_seconds: 0,
                result_server_sequence: 1,
            },
        );
        outbox.chat_public_state(rooms, Vec::new());
        link.chat_close_current();
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::ChatPublic(ChatIntent::CloseRoom(room))
        );
    }
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    link.chat_open_entry(&oteryn_client_ui::chat::ChannelEntry::Room(ChatRoom::Tutor));
    assert!(commands.try_recv().is_err());
    let (link, mut commands, _) = play_channel();
    link.chat_open_help();
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn native_chat_shortcut_rearms_after_application_deactivation()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{Modifier, Modifiers};
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, Some((ChatRoomSet::default(), Vec::new())));
    let mut input = crate::play::PreferenceInput::default();
    let ctrl = Modifiers::one(Modifier::Control);
    let press = |input: &mut crate::play::PreferenceInput| {
        assert!(super::console::native_key(
            &link, input, 0x48, ctrl, true, false, false
        ));
    };
    let help = crate::combat_input::PlayCommand::ChatPublic(oteryn_session::ChatIntent::OpenRoom(
        oteryn_session::ChatRoom::Help,
    ));
    let acknowledge = || {
        outbox.chat_public_result(
            &oteryn_session::ChatIntent::OpenRoom(oteryn_session::ChatRoom::Help),
            &oteryn_session::ChatOutcome {
                command_id: 1,
                status: CommandStatus::Accepted,
                disposition: oteryn_session::ChatDisposition::Ok,
                wait_seconds: 0,
                result_server_sequence: 1,
            },
        );
    };
    press(&mut input);
    assert_eq!(commands.try_recv()?, help);
    acknowledge();
    // Activation while already active must not turn a held key into a new press.
    super::console::native_activation(&mut input, true);
    press(&mut input);
    assert!(commands.try_recv().is_err());
    // The release happens in another application, so this window never sees it.
    super::console::native_activation(&mut input, false);
    super::console::native_activation(&mut input, true);
    press(&mut input);
    assert_eq!(
        commands
            .try_recv()
            .map_err(|_| "shortcut did not dispatch after reactivation")?,
        help
    );
    acknowledge();
    assert!(super::console::native_key(
        &link, &mut input, 0x48, ctrl, false, false, false
    ));
    press(&mut input);
    assert_eq!(commands.try_recv()?, help);
    Ok(())
}

#[test]
fn native_chat_keys_dispatch_saved_bindings_while_composing()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{Modifier, Modifiers};
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, Some((ChatRoomSet::default(), Vec::new())));
    link.chat_open_conversation("Ana");
    link.chat_open_conversation("Bryn");
    let mut input = crate::play::PreferenceInput::default();
    let mut key = |vk, mods| {
        let consumed = super::console::native_key(&link, &mut input, vk, mods, true, false, false);
        assert!(super::console::native_key(
            &link, &mut input, vk, mods, false, false, false
        ));
        consumed
    };
    let initial = link.chat_panel().console.current;
    assert!(key(0x09, Modifiers::NONE));
    assert_ne!(link.chat_panel().console.current, initial);
    assert!(key(0x09, Modifiers::one(Modifier::Shift)));
    assert_eq!(link.chat_panel().console.current, initial);
    let ctrl = Modifiers::one(Modifier::Control);
    assert!(key(0x4f, ctrl));
    assert!(link.chat_channel_dialog().0.open);
    let lens = ctrl.with(Modifier::Alt).with(Modifier::Shift);
    assert!(key(0x47, lens));
    assert!(link.lens_active());
    assert!(key(0x45, ctrl));
    assert_eq!(link.chat_panel().console.channels.len(), 1);
    assert!(key(0x48, ctrl));
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ChatPublic(oteryn_session::ChatIntent::OpenRoom(
            oteryn_session::ChatRoom::Help
        ))
    ));
    // A saved rebind replaces Ctrl+O in this HWND too.
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        let action = m
            .local_preferences
            .custom_hotkeys
            .remove("CTRL+O")
            .ok_or("binding")?;
        m.local_preferences
            .custom_hotkeys
            .insert("ALT+O".into(), action);
    }
    assert!(!super::console::native_key(
        &link, &mut input, 0x4f, ctrl, true, false, false
    ));
    assert!(!super::console::native_key(
        &link, &mut input, 0x4f, ctrl, false, false, false
    ));
    assert!(super::console::native_key(
        &link,
        &mut input,
        0x4f,
        Modifiers::one(Modifier::Alt),
        true,
        false,
        false
    ));
    crate::play::mailbox::lock(&link.mailbox)
        .local_preferences
        .custom_hotkeys
        .insert(
            "A".into(),
            crate::play::CustomAction::Utility {
                action: crate::play::UtilityAction::NextChannel,
            },
        );
    assert!(!super::console::native_key(
        &link,
        &mut input,
        0x41,
        Modifiers::NONE,
        true,
        false,
        false
    ));
    Ok(())
}

#[test]
fn native_chat_tabs_refresh_renamed_captions_with_the_same_count() {
    let mut console = oteryn_client_ui::chat::Console::default();
    console.open_channel(oteryn_client_ui::chat::ChannelTab::Private(11));
    let mut held = console.tab_labels();
    let list = oteryn_session::ChatChannelList {
        own_channel: Some(11),
        ..Default::default()
    };
    console.sync_participants("Ana", Some(&list), &[]);
    let labels = console.tab_labels();
    assert_eq!(labels.len(), held.len());
    assert!(super::console::update_tab_labels(&mut held, &labels));
    assert_eq!(held, labels);
    assert!(!super::console::update_tab_labels(&mut held, &labels));
}

#[test]
fn native_chat_keys_dispatch_saved_editing_and_keypad_bindings()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{Modifier, Modifiers};
    for (chord, vk, extended) in [
        ("ENTER", 0x0d, false),
        ("ESCAPE", 0x1b, false),
        ("KEYPADENTER", 0x0d, true),
        ("ARROWLEFT", 0x25, true),
        ("ARROWUP", 0x26, true),
        ("ARROWRIGHT", 0x27, true),
        ("ARROWDOWN", 0x28, true),
        ("KEYPAD1", 0x61, false),
        ("KEYPAD3", 0x63, false),
        ("KEYPAD7", 0x67, false),
        ("KEYPAD9", 0x69, false),
        ("KEYPAD1", 0x23, false),
        ("KEYPAD3", 0x22, false),
        ("KEYPAD7", 0x24, false),
        ("KEYPAD9", 0x21, false),
    ] {
        let (link, _, outbox) = play_channel();
        outbox.chat_initialize(true);
        {
            let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
            let action = mailbox
                .local_preferences
                .custom_hotkeys
                .remove("CTRL+O")
                .ok_or("binding")?;
            mailbox
                .local_preferences
                .custom_hotkeys
                .insert(format!("ALT+{chord}"), action);
        }
        let mut input = crate::play::PreferenceInput::default();
        let alt = Modifiers::one(Modifier::Alt);
        assert!(
            !super::console::native_key(
                &link,
                &mut input,
                vk,
                Modifiers::NONE,
                true,
                false,
                extended
            ),
            "{chord}"
        );
        assert!(!link.chat_channel_dialog().0.open);
        assert!(!super::console::native_key(
            &link,
            &mut input,
            vk,
            Modifiers::NONE,
            false,
            false,
            extended
        ));
        assert!(
            super::console::native_key(&link, &mut input, vk, alt, true, false, extended),
            "{chord}"
        );
        assert!(link.chat_channel_dialog().0.open, "{chord}");
        assert!(
            super::console::native_key(&link, &mut input, vk, alt, false, false, extended),
            "{chord}"
        );
    }
    Ok(())
}

#[test]
fn usable_channel_tabs_enable_composer_after_unavailable_guild()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ConsoleTab, Mode};
    use oteryn_session::{ChatIntent, ChatRoom};
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    for conversation in [false, true] {
        link.chat_console_tab(ConsoleTab::Guild);
        assert!(!crate::play::feature_0007_chat::input::composer_enabled(
            &link.chat_panel(),
            Mode::Guild
        ));
        if conversation {
            assert!(link.chat_open_conversation("Alice"));
        } else {
            let mut rooms = ChatRoomSet::default();
            rooms.insert(ChatRoom::Help);
            outbox.chat_public_state(rooms, vec![]);
            link.chat_open_help();
        }
        assert!(crate::play::feature_0007_chat::input::composer_enabled(
            &link.chat_panel(),
            Mode::Guild
        ));
        link.chat_text("hello".into());
        link.chat_request(Mode::Guild, "");
        let crate::combat_input::PlayCommand::ChatPublic(intent) = commands.try_recv()? else {
            return Err("chat send command".into());
        };
        if conversation {
            assert!(
                matches!(intent, ChatIntent::Private { recipient_name, text } if recipient_name == "Alice" && text == "hello")
            );
        } else {
            assert!(
                matches!(intent, ChatIntent::Room { room: ChatRoom::Help, text } if text == "hello")
            );
        }
        crate::play::mailbox::lock(&link.mailbox).chat.pending = false;
    }
    Ok(())
}

#[test]
fn chat_snapshot_restarts_extension_notices_and_joined_tabs() {
    use crate::play::mailbox::lock;
    use oteryn_client_ui::chat::{ChannelTab, ChatExtras};
    use oteryn_client_ui::chat_channel_participants::{NoticeKind, NoticeLine};
    let (link, _, outbox) = play_channel();
    let extras = |serial, name: &str| ChatExtras {
        joined: Some(vec![120]),
        notices: Some(vec![NoticeLine {
            serial,
            channel_id: 120,
            kind: NoticeKind::Joined,
            name: name.into(),
        }]),
        ..Default::default()
    };
    lock(&link.mailbox)
        .chat
        .apply_extras("Ari", None, extras(9, "Before"));
    assert!(
        link.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Private(120))
    );
    outbox.push(vec![oteryn_session::SessionEvent::ChatSnapshot(
        oteryn_session::AppliedDelta {
            server_sequence: 10,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::ChatLog::default(),
        },
    )]);
    {
        let mut mailbox = lock(&link.mailbox);
        // The replacement's empty private-channel list removes the old tabs.
        mailbox.chat.console.sync_private(None);
        assert!(
            !mailbox
                .chat
                .console
                .channels
                .contains(&ChannelTab::Private(120))
        );
        mailbox.chat.apply_extras("Ari", None, extras(1, "After"));
        mailbox.chat.apply_extras("Ari", None, extras(1, "After"));
    }
    let panel = link.chat_panel();
    assert_eq!(panel.console.channel_notices.len(), 1);
    assert_eq!(panel.console.channel_notices[0].name, "After");
    assert!(panel.console.channels.contains(&ChannelTab::Private(120)));
}

#[test]
fn channel_dialog_reuses_a_conversation_with_different_name_case()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelTab, ConsoleTab};
    use oteryn_input_actions::{Modifier, Modifiers};
    let (link, mut commands, _outbox) = play_channel();
    assert!(link.chat_open_conversation("Bryn"));
    link.chat_console_tab(ConsoleTab::All);
    let mut input = crate::play::PreferenceInput::default();
    assert!(super::console::native_key(
        &link,
        &mut input,
        0x4f,
        Modifiers::one(Modifier::Control),
        true,
        false,
        false
    ));
    assert!(link.chat_channel_dialog().0.open);
    link.chat_channel_dialog_name(" bryn ");
    assert!(link.chat_channel_dialog_confirm());
    let panel = link.chat_panel();
    let tab = ChannelTab::Conversation("Bryn".into());
    assert_eq!(panel.console.channels, std::slice::from_ref(&tab));
    assert_eq!(panel.console.current, Some(tab));
    assert_eq!(panel.console.tab_index(), 1);
    link.chat_close_current();
    assert!(link.chat_panel().console.channels.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn parity_a_inline_chat_commands_override_channel_and_keep_private_prefix()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_session::{ChatIntent, ChatSpeechMode};
    for (text, expected) in [
        (
            "#w hello",
            ChatIntent::Say {
                mode: ChatSpeechMode::Whisper,
                text: "hello".into(),
            },
        ),
        (
            "#y help",
            ChatIntent::Say {
                mode: ChatSpeechMode::Yell,
                text: "help".into(),
            },
        ),
        (
            "*Alice* private message",
            ChatIntent::Private {
                recipient_name: "Alice".into(),
                text: "private message".into(),
            },
        ),
        (
            "@Alice@ private message",
            ChatIntent::Private {
                recipient_name: "Alice".into(),
                text: "private message".into(),
            },
        ),
    ] {
        for route in 0..3 {
            let (link, mut commands, outbox) = play_channel();
            outbox.chat_initialize(true);
            if route == 1 {
                crate::play::mailbox::lock(&link.mailbox)
                    .chat
                    .console
                    .open_channel(oteryn_client_ui::chat::ChannelTab::Room(
                        oteryn_session::ChatRoom::Help,
                    ));
            }
            if route == 2 {
                assert!(link.assign_bar_action(
                    0,
                    crate::play::BarAction::Text {
                        text: text.into(),
                        send_automatically: true
                    }
                ));
                link.cast_spell_slot(std::num::NonZeroU32::MIN);
            } else {
                link.chat_text(text.into());
                link.chat_request(oteryn_client_ui::chat::Mode::Say, "");
            }
            assert!(
                matches!(commands.try_recv()?, PlayCommand::ChatPublic(intent) if intent == expected)
            );
            if route != 2 && text.starts_with('*') {
                assert_eq!(link.chat_panel().text, "*Alice* ");
            }
        }
    }
    Ok(())
}

#[test]
fn enabled_speaker_levels_query_the_first_line_after_login()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    let mut settings = crate::play::SettingsState::new(None);
    settings.preferences.console.levels = true;
    outbox.chat_initialize(true);
    settings.sync_local_preferences(&link);
    assert!(commands.try_recv().is_err());
    outbox.chat_public_state(
        ChatRoomSet::default(),
        vec![ChatLine::Private {
            speaker_name: "Ada".into(),
            text: "Hello".into(),
        }],
    );
    settings.sync_local_preferences(&link);
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("level command".into());
    };
    assert_eq!(
        oteryn_client_runtime::chat::console::decode_names(&command.payload),
        Some(vec!["Ada".into()])
    );
    outbox.console_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let retry = loop {
        settings.sync_local_preferences(&link);
        if let Ok(crate::combat_input::PlayCommand::Feature(retry)) = commands.try_recv() {
            break retry;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "unchanged speaker did not retry"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert_eq!(retry.payload, command.payload);
    outbox.console_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: oteryn_client_runtime::chat::console::encode_levels(&[Some(7)]).ok_or("encode")?,
    });
    settings.sync_local_preferences(&link);
    assert!(commands.try_recv().is_err());
    assert!(panel_text(&link.chat_panel()).contains("Ada [7]"));
    Ok(())
}

#[test]
fn sequenced_system_feedback_reaches_the_party_panel() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::chat::line_extended::{ChatLineBody, decode_chat_line_extended};
    let (link, _, outbox) = play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.party.awaiting_shared_feedback = true;
        mailbox.party.typed_feedback = true;
    }
    let decoded = decode_chat_line_extended(b"\x08\x09\x3a\x11shared experience\x68\x07")
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(decoded.line_sequence, Some(7));
    let ChatLineBody::Line(value) = decoded.body else {
        return Err("expected chat line".into());
    };
    outbox.push(vec![oteryn_session::SessionEvent::ChatLine(
        oteryn_session::AppliedDelta {
            server_sequence: 9,
            base_revision: 6,
            new_revision: 7,
            value,
        },
    )]);
    assert_eq!(
        link.party_panel().server_feedback.as_deref(),
        Some("shared experience")
    );
    #[cfg(bevy_shell)]
    {
        let notices = link.take_window_notices();
        assert_eq!(notices.len(), 1);
        assert_eq!(
            notices[0].kind,
            crate::play::feature_local_text_messages::view::NoticeKind::System
        );
        assert_eq!(notices[0].text, "shared experience");
    }
    Ok(())
}

#[test]
fn speaker_level_query_failures_reach_the_chat_feedback() -> Result<(), Box<dyn std::error::Error>>
{
    for (status, expected) in [
        (
            CommandStatus::Rejected,
            "The server refused the speaker level request",
        ),
        (CommandStatus::Accepted, "Invalid speaker level reply"),
    ] {
        let (link, mut commands, outbox) = play_channel();
        outbox.chat_initialize(true);
        outbox.chat_public_state(
            ChatRoomSet::default(),
            vec![ChatLine::Private {
                speaker_name: "Bryn".into(),
                text: "Hello".into(),
            }],
        );
        link.console_display(ConsoleDisplay {
            levels: true,
            ..Default::default()
        })?;
        assert!(matches!(
            commands.try_recv()?,
            crate::combat_input::PlayCommand::Feature(command) if command.kind == 6117
        ));
        outbox.console_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: Vec::new(),
        });
        let panel = link.chat_panel();
        assert_eq!(panel.feedback.as_deref(), Some(expected));
        assert!(panel.console.metadata.pending.is_none());
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_charm_damage_line_does_not_hide_messages_after_clear() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, _, outbox) = play_channel();
    outbox.chat_initialize(true);
    let panel = link.chat_panel();
    link.chat_clear_transcript(
        panel.scope,
        panel.console.tab,
        panel.console.current.as_ref(),
    );
    let lines = vec![
        ChatLine::Private {
            speaker_name: "Bryn".into(),
            text: "Hello".into(),
        },
        ChatLine::System {
            text: "A rat loses 40 hitpoints due to your attack. (enflame charm)".into(),
        },
    ];
    outbox.push(
        lines
            .iter()
            .map(|line| {
                oteryn_session::SessionEvent::ChatLine(oteryn_session::AppliedDelta {
                    server_sequence: 1,
                    base_revision: 1,
                    new_revision: 2,
                    value: line.clone(),
                })
            })
            .collect(),
    );
    outbox.chat_public_state(ChatRoomSet::default(), lines.clone());
    let panel = link.chat_panel();
    let shown = panel
        .transcript_after_clear(panel.console.tab, panel.console.current.as_ref())
        .lines
        .clone();
    assert_eq!(shown, lines);
    Ok(())
}

/// `login.lua` sends the boosted lines as `MESSAGE_BOOSTED_CREATURE`; the rest are status lines.
#[cfg(bevy_shell)]
#[test]
fn the_boosted_lines_of_a_login_are_told_apart_from_other_system_lines() {
    use crate::play::feature_local_text_messages::view::NoticeKind;
    let (link, _, outbox) = play_channel();
    outbox.chat_initialize(true);
    for (text, kind) in [
        (
            "Today's boosted creature: Rat.\nBoosted creatures yield more experience points.",
            NoticeKind::Boosted,
        ),
        (
            "Today's boosted boss: Ferumbras.\nBoosted bosses contain more loot.",
            NoticeKind::Boosted,
        ),
        ("The key does not match.", NoticeKind::System),
    ] {
        outbox.push(vec![oteryn_session::SessionEvent::ChatLine(
            oteryn_session::AppliedDelta {
                server_sequence: 1,
                base_revision: 1,
                new_revision: 2,
                value: ChatLine::System { text: text.into() },
            },
        )]);
        let told: Vec<_> = (link.take_window_notices().into_iter())
            .map(|notice| (notice.kind, notice.text))
            .collect();
        assert_eq!(told, [(kind, text.to_owned())]);
    }
}
