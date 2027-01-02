use super::*;

#[test]
fn chat_hotkey_presets_follow_the_live_composer_context() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::play::SettingsState;
    use oteryn_client_ui::chat::ComposerMode;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, _, _) = play_channel();
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("cgopt-chat-context.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.apply_chat_preset(false)?;
    settings.sync_chat_context(&link);
    let saved = std::fs::read(&path)?;
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox).chat.console.mode,
        ComposerMode::Off
    );
    let press = NormalizedInputEvent::Key {
        code: KeyCode::new(26)?,
        modifiers: Modifiers::NONE,
        state: ButtonState::Pressed,
        repeat: false,
    };
    assert!(matches!(
        settings.input(&[press]).0.as_slice(),
        [NormalizedInputEvent::Key {
            code: KeyCode::ARROW_UP,
            ..
        }]
    ));
    crate::play::mailbox::lock(&link.mailbox).chat.console.mode = ComposerMode::Temporary;
    settings.sync_chat_context(&link);
    assert!(
        !settings
            .preferences
            .keybindings
            .contains_key("0013-paced-movement-move-north")
    );
    assert_eq!(std::fs::read(&path)?, saved);
    crate::play::mailbox::lock(&link.mailbox)
        .chat
        .console
        .sent();
    settings.sync_chat_context(&link);
    assert_eq!(
        settings
            .preferences
            .keybindings
            .get("0013-paced-movement-move-north")
            .map(String::as_str),
        Some("W")
    );
    settings.manual_hotkeys();
    crate::play::mailbox::lock(&link.mailbox).chat.console.mode = ComposerMode::On;
    settings.sync_chat_context(&link);
    assert_eq!(
        settings
            .preferences
            .keybindings
            .get("0013-paced-movement-move-north")
            .map(String::as_str),
        Some("W")
    );
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn loaded_hotkey_profile_preserves_manual_routes_in_live_chat_context()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::SettingsState;
    use oteryn_client_ui::chat::ComposerMode;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, _, _) = play_channel();
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("cgopt-profile-context.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    let mut manual = settings.preferences.clone();
    manual.general_hotkey_preset(false)?;
    manual.save_hotkey_profile("manual movement")?;
    settings.apply(manual);
    // A pending preset must not survive an explicit profile selection.
    settings.apply_chat_preset(true)?;
    let mut profile = settings.preferences.clone();
    profile.load_hotkey_profile("manual movement")?;
    settings.apply(profile);
    crate::play::mailbox::lock(&link.mailbox).chat.console.mode = ComposerMode::Off;
    settings.sync_chat_context(&link);
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox).chat.console.mode,
        ComposerMode::Off
    );
    assert!(!settings.preferences.chat_context_hotkeys);
    let forward = KeyCode::new(26)?;
    for mode in [ComposerMode::On, ComposerMode::Temporary, ComposerMode::Off] {
        crate::play::mailbox::lock(&link.mailbox).chat.console.mode = mode;
        settings.sync_chat_context(&link);
        let gesture =
            [ButtonState::Pressed, ButtonState::Released].map(|state| NormalizedInputEvent::Key {
                code: forward,
                modifiers: Modifiers::NONE,
                state,
                repeat: false,
            });
        assert!(matches!(
            settings.input(&gesture).0.first(),
            Some(NormalizedInputEvent::Key {
                code: KeyCode::ARROW_UP,
                ..
            })
        ));
    }
    for open in [false, true] {
        crate::play::mailbox::lock(&link.mailbox).chat.open = open;
        let gesture =
            [ButtonState::Pressed, ButtonState::Released].map(|state| NormalizedInputEvent::Key {
                code: forward,
                modifiers: Modifiers::NONE,
                state,
                repeat: false,
            });
        assert!(matches!(
            settings.input_from_play(&gesture, &link).0.first(),
            Some(NormalizedInputEvent::Key {
                code: KeyCode::ARROW_UP,
                ..
            })
        ));
    }
    let restarted = SettingsState::new(Some(path.clone()));
    assert!(!restarted.preferences.chat_context_hotkeys);
    assert_eq!(
        restarted
            .preferences
            .keybindings
            .get("0013-paced-movement-move-north")
            .map(String::as_str),
        Some("W")
    );
    let mut invalid = settings.preferences.clone();
    let before = invalid.clone();
    assert!(invalid.load_hotkey_profile("missing").is_err());
    assert_eq!(invalid, before);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn docked_chat_mode_controls_the_real_wasd_route() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::SettingsState;
    use oteryn_client_ui::chat::{ComposerMode, Mode};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, mut commands, _outbox) = play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.chat.open = true;
        mailbox.chat.selected = true;
    }
    let mut settings = SettingsState::new(None);
    let code = KeyCode::new(26)?;
    let gesture =
        [ButtonState::Pressed, ButtonState::Released].map(|state| NormalizedInputEvent::Key {
            code,
            state,
            modifiers: Modifiers::NONE,
            repeat: false,
        });
    let first = |settings: &mut SettingsState| {
        settings.sync_chat_context(&link);
        settings
            .control_events_at(
                &gesture,
                link.preference_chat_open(),
                std::time::Duration::ZERO,
            )
            .first()
            .and_then(|event| match event {
                NormalizedInputEvent::Key { code, .. } => Some(*code),
                _ => None,
            })
    };
    assert_eq!(
        first(&mut settings),
        Some(code),
        "chat On preserves typed W"
    );
    link.chat_set_mode(ComposerMode::Auto);
    assert!(
        !link.preference_chat_open(),
        "chat Auto leaves the keys with the game until the input is clicked"
    );
    assert_eq!(first(&mut settings), Some(KeyCode::ARROW_UP));
    link.chat_auto_focus(true);
    assert!(link.preference_chat_open());
    assert_eq!(
        first(&mut settings),
        Some(code),
        "a clicked Auto input types W"
    );
    link.chat_auto_focus(false);
    assert_eq!(first(&mut settings), Some(KeyCode::ARROW_UP));
    link.chat_console_mode();
    assert_eq!(link.chat_panel().console.mode, ComposerMode::Off);
    assert!(
        !link.preference_chat_open(),
        "an open docked pane with chat Off is not a text-input context"
    );
    assert_eq!(first(&mut settings), Some(KeyCode::ARROW_UP));
    let control = Modifiers::one(oteryn_input_actions::Modifier::Control);
    // Q, E, Z and C walk to the corners; Ctrl turns with W, A, S and D alone.
    for (letter, modifiers, wanted) in [
        (20, Modifiers::NONE, 95),
        (8, Modifiers::NONE, 97),
        (29, Modifiers::NONE, 89),
        (6, Modifiers::NONE, 91),
        (7, control, 79),
        (6, control, 6),
    ] {
        let stroke = [ButtonState::Pressed, ButtonState::Released].map(|state| {
            KeyCode::new(letter).map(|code| NormalizedInputEvent::Key {
                code,
                state,
                modifiers,
                repeat: false,
            })
        });
        let [press, release] = stroke;
        let routed = settings.control_events_at(
            &[press?, release?],
            link.preference_chat_open(),
            std::time::Duration::ZERO,
        );
        assert_eq!(routed.len(), 2);
        for event in routed {
            assert!(
                matches!(event, NormalizedInputEvent::Key { code, modifiers: held, .. }
                    if code.get() == wanted && held == modifiers),
                "letter {letter}"
            );
        }
    }
    link.chat_set_mode(ComposerMode::Temporary);
    assert_eq!(first(&mut settings), Some(code));
    link.chat_text("one temporary message".into());
    link.chat_request(Mode::Say, "");
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, crate::combat_input::PlayCommand::ChatPublic(_)))
    );
    assert_eq!(link.chat_panel().console.mode, ComposerMode::Off);
    assert_eq!(
        first(&mut settings),
        Some(KeyCode::ARROW_UP),
        "sending ends temporary chat and restores movement"
    );
    Ok(())
}

#[test]
fn chosen_chat_mode_persists_per_character_and_restores_next_session()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::SettingsState;
    use oteryn_client_ui::chat::ComposerMode;
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("cgopt-chat-mode.json");
    let _ = std::fs::remove_file(&path);
    let (link, _, _) = play_channel();
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.sync_chat_context(&link);
    assert_eq!(link.chat_panel().console.mode, ComposerMode::On);
    assert!(!path.exists(), "an untouched mode writes nothing");
    link.chat_set_mode(ComposerMode::Auto);
    settings.sync_chat_context(&link);
    assert_eq!(
        settings.preferences.chat_mode,
        Some(crate::play::feature_local_reference_preferences::settings::ChatMode::Auto)
    );
    // A one-message composer from Chat Off is not a new choice.
    link.chat_console_mode();
    settings.sync_chat_context(&link);
    link.chat_set_mode(ComposerMode::Temporary);
    settings.sync_chat_context(&link);
    let saved = std::fs::read(&path)?;
    link.chat_set_mode(ComposerMode::Off);
    settings.sync_chat_context(&link);
    assert_eq!(std::fs::read(&path)?, saved);
    link.chat_set_mode(ComposerMode::Auto);
    settings.sync_chat_context(&link);
    assert_eq!(link.chat_panel().console.mode, ComposerMode::Auto);
    // The next session of the character starts in the saved mode.
    let (next, _, _) = play_channel();
    let mut restarted = SettingsState::new(Some(path.clone()));
    restarted.sync_chat_context(&next);
    assert_eq!(next.chat_panel().console.mode, ComposerMode::Auto);
    assert!(!next.chat_panel().console.can_send());
    let _ = std::fs::remove_file(&path);
    Ok(())
}

#[test]
fn opened_local_chat_channels_restore_after_restart() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("channels.json");
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    let (link, _, _) = play_channel();
    settings.sync_chat_context(&link);
    for tab in [ChannelTab::Loot, ChannelTab::ServerLog, ChannelTab::Npc] {
        link.chat_open_entry(&ChannelEntry::Local(tab));
    }
    link.chat_close_current();
    settings.sync_chat_context(&link);
    let mut restored = crate::play::SettingsState::new(Some(path));
    let (next, _, _) = play_channel();
    restored.sync_chat_context(&next);
    assert_eq!(
        next.chat_panel().console.channels,
        vec![ChannelTab::Loot, ChannelTab::ServerLog]
    );
    Ok(())
}

#[test]
fn a_saved_room_the_character_may_not_enter_is_asked_for_once()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ChatIntent, ChatRoom};
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    let mut settings = crate::play::SettingsState::new(None);
    settings.preferences.console.public_rooms = ChatRoom::ALL.map(|room| room == ChatRoom::Help);
    settings.sync_chat_context(&link);
    let open = ChatIntent::OpenRoom(ChatRoom::Help);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ChatPublic(intent) if intent == open
    ));
    outbox.chat_public_result(
        &open,
        &oteryn_session::ChatOutcome {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            disposition: oteryn_session::ChatDisposition::NotAllowed,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );
    // No retry wait here: only the refusal keeps the saved room from being asked for again.
    let mut again = crate::play::SettingsState::new(None);
    again.preferences.console.public_rooms = settings.preferences.console.public_rooms;
    again.sync_chat_context(&link);
    assert!(commands.try_recv().is_err());
    assert!(again.preferences.console.public_rooms.contains(&true));
    Ok(())
}

#[test]
fn saved_channels_request_public_membership_and_restore_conversations()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_session::{ChatIntent, ChatRoom, ChatRoomSet};
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("channels.json");
    let (link, _, outbox) = play_channel();
    outbox.chat_initialize(true);
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    settings.sync_chat_context(&link);
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::Help);
    outbox.chat_public_state(rooms, vec![]);
    link.chat_open_conversation("Ada");
    settings.sync_chat_context(&link);
    let mut restored = crate::play::SettingsState::new(Some(path));
    let (next, mut commands, next_outbox) = play_channel();
    next_outbox.chat_initialize(true);
    restored.sync_chat_context(&next);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ChatPublic(ChatIntent::OpenRoom(ChatRoom::Help))
    ));
    let channels = next.chat_panel().console.channels;
    assert!(channels.contains(&ChannelTab::Conversation("Ada".into())));
    assert!(!channels.contains(&ChannelTab::Room(ChatRoom::Help)));
    let open = ChatIntent::OpenRoom(ChatRoom::Help);
    next_outbox.chat_public_result(
        &open,
        &oteryn_session::ChatOutcome {
            command_id: 1,
            status: oteryn_session::CommandStatus::Rejected,
            disposition: oteryn_session::ChatDisposition::Rejected,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        restored.sync_chat_context(&next);
        if let Ok(crate::combat_input::PlayCommand::ChatPublic(intent)) = commands.try_recv() {
            assert_eq!(intent, open);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "refused saved room never retried"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    next_outbox.chat_public_result(
        &open,
        &oteryn_session::ChatOutcome {
            command_id: 2,
            status: oteryn_session::CommandStatus::Accepted,
            disposition: oteryn_session::ChatDisposition::Ok,
            wait_seconds: 0,
            result_server_sequence: 2,
        },
    );
    next_outbox.chat_public_state(rooms, vec![]);
    restored.sync_chat_context(&next);
    restored.reset_defaults()?;
    restored.sync_chat_context(&next);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ChatPublic(ChatIntent::CloseRoom(ChatRoom::Help))
    ));
    restored.sync_chat_context(&next);
    assert_eq!(restored.preferences.console.public_rooms, [false; 8]);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn character_channel_restore_waits_for_background_preferences()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::SettingsState;
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
    use std::time::{Duration, Instant};
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("prefs.json");
    let mut saved = SettingsState::new(Some(path.clone()));
    saved.select_character(Some([7; 16]));
    let (old, _, _) = play_channel();
    saved.sync_chat_context(&old);
    old.chat_open_entry(&ChannelEntry::Local(ChannelTab::Loot));
    saved.sync_chat_context(&old);
    let (new, _, _) = play_channel();
    let mut settings = SettingsState::new(Some(path));
    settings.use_background_preferences();
    settings.select_character(Some([7; 16]));
    settings.sync_chat_context(&new);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !settings.poll_background_save().replaced {
        if Instant::now() >= deadline {
            return Err("character load timed out".into());
        }
        std::thread::yield_now();
    }
    settings.sync_chat_context(&new);
    assert!(
        new.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Loot)
    );
    Ok(())
}

#[test]
fn picker_sort_set_in_game_survives_restarting_at_login() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    settings.select_character(Some([9; 16]));
    let mut preferences = settings.preferences.clone();
    preferences.miscellaneous.character_sort_column = 2;
    preferences.miscellaneous.character_sort_descending = true;
    settings.apply(preferences);
    let login = crate::play::SettingsState::new(Some(path)).preferences;
    assert_eq!(login.miscellaneous.character_sort_column, 2);
    assert!(login.miscellaneous.character_sort_descending);
    Ok(())
}

#[test]
fn saved_public_channel_survives_a_session_without_its_capability()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ChatIntent, ChatRoom, ChatRoomSet};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("prefs.json");
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    let (first, _, outbox) = play_channel();
    outbox.chat_initialize(true);
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::Tutor);
    outbox.chat_public_initialize(true, Some((rooms, vec![])));
    settings.sync_chat_context(&first);
    let (second, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    settings.sync_chat_context(&second);
    assert!(commands.try_recv().is_err());
    let mut restarted = crate::play::SettingsState::new(Some(path));
    let (third, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, None);
    restarted.sync_chat_context(&third);
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ChatPublic(ChatIntent::OpenRoom(ChatRoom::Tutor))
    ));
    Ok(())
}

#[test]
fn a_saved_room_refused_for_good_is_not_asked_for_again() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_session::{ChatDisposition, ChatIntent, ChatOutcome, ChatRoom};
    let mut settings = crate::play::SettingsState::new(None);
    let tutor = ChatRoom::ALL
        .into_iter()
        .position(|room| room == ChatRoom::Tutor)
        .ok_or("tutor")?;
    settings.preferences.console.public_rooms[tutor] = true;
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, None);
    settings.sync_chat_context(&link);
    let crate::combat_input::PlayCommand::ChatPublic(intent) = commands.try_recv()? else {
        return Err("no room was asked for".into());
    };
    assert_eq!(intent, ChatIntent::OpenRoom(ChatRoom::Tutor));
    outbox.chat_public_result(
        &intent,
        &ChatOutcome {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            disposition: ChatDisposition::NotAllowed,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );
    settings.sync_chat_context(&link);
    // The wait before the next attempt is over.
    settings.forget_room_retries();
    settings.sync_chat_context(&link);
    assert!(commands.try_recv().is_err(), "asked again");
    assert!(settings.preferences.console.public_rooms[tutor]);
    Ok(())
}

#[test]
fn guild_channel_opens_automatically_on_login_and_can_be_closed()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("prefs.json");
    let mut settings = crate::play::SettingsState::new(Some(path));
    let (link, _, outbox) = play_channel();
    outbox.chat_initialize(true);

    let member = |link: &crate::play::PlayLink| {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        oteryn_client_ui::chat_guild_room::replace_state(
            &mut mailbox.chat,
            true,
            oteryn_session::GuildRoomState::Member {
                guild_id: [1; 16],
                rank: 1,
                motd: "Welcome".into(),
            },
        );
    };
    settings.sync_chat_context(&link);
    assert!(
        !link
            .chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Guild)
    );

    member(&link);
    settings.sync_chat_context(&link);
    assert!(
        link.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Guild)
    );

    link.chat_open_entry(&ChannelEntry::Local(ChannelTab::Guild));
    link.chat_close_current();
    settings.sync_chat_context(&link);
    assert!(
        !link
            .chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Guild)
    );

    let (next, _, next_outbox) = play_channel();
    next_outbox.chat_initialize(true);
    member(&next);
    settings.sync_chat_context(&next);
    assert!(
        next.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Guild)
    );
    Ok(())
}

#[test]
fn guild_channel_restore_requires_confirmed_membership() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("prefs.json");
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    let member = |link: &crate::play::PlayLink| {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        m.chat.selected = true;
        m.chat.guild_selected = true;
        m.chat.guild = oteryn_session::GuildRoomState::Member {
            guild_id: [1; 16],
            rank: 1,
            motd: String::new(),
        };
    };
    let (link, _, _) = play_channel();
    member(&link);
    settings.sync_chat_context(&link);
    link.chat_open_entry(&ChannelEntry::Local(ChannelTab::Guild));
    settings.sync_chat_context(&link);
    let (next, _, _) = play_channel();
    settings.sync_chat_context(&next);
    assert!(
        !next
            .chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Guild)
    );
    member(&next);
    settings.sync_chat_context(&next);
    assert!(
        next.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Guild)
    );
    Ok(())
}

#[test]
fn replacing_preferences_restores_tabs_before_recording_the_open_console()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::ChannelTab;
    let folder = tempfile::tempdir()?;
    let profile = folder.path().join("profile.json");
    let transfer = folder.path().join("transfer.json");
    let mut settings = crate::play::SettingsState::new(Some(profile));
    let (link, _commands, outbox) = play_channel();
    let mut imported = settings.preferences.clone();
    imported.console.local_channels = [false, false, true];
    imported.console.conversations = vec!["Ada".into()];
    let mut exported = crate::play::SettingsState::new(None);
    exported.apply(imported);
    exported.export_to(&transfer)?;
    settings.sync_chat_context(&link);
    link.chat_open_conversation("Bryn");
    settings.sync_chat_context(&link);
    settings.import_from(&transfer)?;
    let verify = |settings: &mut crate::play::SettingsState| {
        settings.sync_chat_context(&link);
        assert_eq!(
            settings.preferences.console.local_channels,
            [false, false, true]
        );
        assert_eq!(settings.preferences.console.conversations, ["Ada"]);
        let console = link.chat_panel().console;
        assert!(console.channels.contains(&ChannelTab::Npc));
        assert!(!console.channels.contains(&ChannelTab::Loot));
        assert!(!console.channels.contains(&ChannelTab::ServerLog));
        assert!(
            console
                .current
                .as_ref()
                .is_none_or(|tab| console.channels.contains(tab))
        );
    };
    verify(&mut settings);
    settings.reset_defaults()?;
    settings.sync_chat_context(&link);
    assert!(settings.preferences.console.conversations.is_empty());
    settings.restore_backup()?;
    verify(&mut settings);
    outbox.screenshot_activity_handoff()?;
    verify(&mut settings);
    Ok(())
}
