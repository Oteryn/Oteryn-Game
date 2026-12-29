use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::chat_public_channels::{
    ChatDisposition, ChatIntent, ChatLine, ChatOutcome, ChatRoomSet,
};
use oteryn_client_ui::chat::{Mode, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[path = "npc_voice.rs"]
mod npc_voice;

struct Peer {
    commands: Arc<Mutex<Vec<ChatIntent>>>,
    rooms: ChatRoomSet,
    lines: Vec<ChatLine>,
}

impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 7
    }
    fn chat_state(&self) -> Option<(ChatRoomSet, Vec<ChatLine>)> {
        Some((self.rooms, self.lines.clone()))
    }
    fn chat_clear_oldest(&mut self) {
        if !self.lines.is_empty() {
            self.lines.remove(0);
        }
    }
    async fn chat_public(&mut self, intent: &ChatIntent) -> Result<ChatOutcome, SessionError> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(intent.clone());
        match intent {
            ChatIntent::Private { text, .. } => self.lines.push(ChatLine::Private {
                speaker_name: "Player One".into(),
                text: text.clone(),
            }),
            ChatIntent::Say { .. } => {}
            _ => return Err(SessionError::SessionUnusable),
        }
        Ok(ChatOutcome {
            command_id: 1,
            status: CommandStatus::Accepted,
            disposition: ChatDisposition::Ok,
            wait_seconds: 0,
            result_server_sequence: 1,
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

async fn wait_for(
    link: &PlayLink,
    predicate: impl Fn(&oteryn_client_ui::chat::ChatPanel) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if predicate(&link.chat_panel()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn local_chat_input_reaches_session_and_received_private_message_is_visible() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let commands = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    commands: Arc::clone(&commands),
                    rooms: ChatRoomSet::default(),
                    lines: vec![],
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                wait_for(&link, |panel| panel.selected).await?;
                link.chat_text("hello".into());
                link.chat_request(Mode::Say, "");
                wait_for(&link, |panel| !panel.pending).await?;
                link.chat_request(Mode::Private, "Player One");
                wait_for(&link, |panel| !panel.lines.is_empty()).await?;
                assert!(panel_text(&link.chat_panel()).contains("[Private] Player One: hello"));
                let sent = commands.lock().unwrap_or_else(PoisonError::into_inner).clone();
                assert!(matches!(sent.as_slice(), [ChatIntent::Say { .. }, ChatIntent::Private { recipient_name, .. }] if recipient_name == "Player One"));
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "local chat UI test thread panicked")?
}

#[path = "console.rs"]
mod console;

#[test]
fn n021_alt_d_selects_the_default_tab_and_keypad_enter_turns_the_chat_on()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ComposerMode, ConsoleTab};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, _, _) = crate::play::play_channel();
    let press =
        |code: u16, modifiers| -> Result<[NormalizedInputEvent; 1], Box<dyn std::error::Error>> {
            Ok([NormalizedInputEvent::Key {
                code: KeyCode::new(code)?,
                state: ButtonState::Pressed,
                modifiers,
                repeat: false,
            }])
        };
    let open = || crate::play::mailbox::lock(&link.mailbox).chat.open;
    assert!(!open());
    link.chat_console_tab(ConsoleTab::Guild);
    assert!(link.chat_input(&press(7, Modifiers::one(Modifier::Alt))?));
    assert!(open(), "Alt+D opens the console it selects the tab of");
    crate::play::mailbox::lock(&link.mailbox).chat.open = false;
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox).chat.console.tab,
        ConsoleTab::All
    );
    link.chat_set_mode(ComposerMode::Off);
    assert!(link.chat_input(&press(88, Modifiers::NONE)?));
    assert!(open(), "Keypad Enter opens the console");
    assert_eq!(
        crate::play::mailbox::lock(&link.mailbox).chat.console.mode,
        ComposerMode::On
    );
    Ok(())
}

/// The reference opens the switched-off chat with Enter; an open chat keeps its own Enter.
#[test]
fn enter_opens_only_the_switched_off_chat() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::ComposerMode;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, _, _) = crate::play::play_channel();
    let enter = [NormalizedInputEvent::Key {
        code: KeyCode::new(40)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }];
    for (mode, after) in [
        (ComposerMode::On, None),
        (ComposerMode::Auto, None),
        (ComposerMode::Off, Some(ComposerMode::On)),
    ] {
        crate::play::mailbox::lock(&link.mailbox).chat.console.mode = mode;
        assert_eq!(link.chat_input(&enter), after.is_some(), "{mode:?}");
        assert_eq!(link.chat_panel().console.mode, after.unwrap_or(mode));
    }
    Ok(())
}

#[test]
fn channel_dialog_opens_a_private_message_tab_by_name_and_cancels_cleanly() {
    use oteryn_client_ui::chat::ChannelTab;
    let (link, _commands, _outbox) = play_channel();
    link.chat_channel_dialog_open();
    let (dialog, rows) = link.chat_channel_dialog();
    assert!(dialog.open);
    // Without a server list the dialog still offers the three local tabs.
    assert!(rows.iter().any(|row| row.starts_with("Loot")));
    link.chat_channel_dialog_cancel();
    assert!(!link.chat_channel_dialog().0.open);
    assert!(!link.chat_channel_dialog_confirm());
    link.chat_channel_dialog_open();
    link.chat_channel_dialog_name(" Bryn ");
    assert!(link.chat_channel_dialog_confirm());
    let panel = link.chat_panel();
    assert!(!panel.console.dialog.open);
    assert_eq!(
        panel.console.current,
        Some(ChannelTab::Conversation("Bryn".into()))
    );
    // A name that cannot be a player closes the dialog and says why.
    link.chat_channel_dialog_open();
    link.chat_channel_dialog_name(&"x".repeat(121));
    assert!(!link.chat_channel_dialog_confirm());
    assert!(link.chat_panel().feedback.is_some());
}

#[test]
fn clear_oldest_utility_survives_session_publish_and_new_chat() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let peer = Peer {
                    commands: Arc::new(Mutex::new(Vec::new())),
                    rooms: ChatRoomSet::default(),
                    lines: vec![
                        ChatLine::Private {
                            speaker_name: "Bryn".into(),
                            text: "oldest".into(),
                        },
                        ChatLine::Private {
                            speaker_name: "Bryn".into(),
                            text: "retained".into(),
                        },
                    ],
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                wait_for(&link, |panel| panel.lines.len() == 2).await?;
                assert!(link.utility_action(crate::play::UtilityAction::ClearOldestMessage));
                wait_for(&link, |panel| panel.lines.len() == 1).await?;
                // Say produces a result/publication with the same retained log.
                link.chat_text("publish".into());
                link.chat_request(Mode::Say, "");
                wait_for(&link, |panel| !panel.pending).await?;
                assert_eq!(
                    link.chat_panel().lines,
                    vec![ChatLine::Private {
                        speaker_name: "Bryn".into(),
                        text: "retained".into(),
                    }]
                );
                link.chat_text("incoming".into());
                link.chat_request(Mode::Private, "Bryn");
                wait_for(&link, |panel| panel.lines.len() == 2).await?;
                assert!(!panel_text(&link.chat_panel()).contains("oldest"));
                assert!(panel_text(&link.chat_panel()).contains("incoming"));
                assert!(link.utility_action(crate::play::UtilityAction::ClearOldestMessage));
                wait_for(&link, |panel| panel.lines.len() == 1).await?;
                assert!(panel_text(&link.chat_panel()).contains("incoming"));
                assert!(link.utility_action(crate::play::UtilityAction::ClearOldestMessage));
                wait_for(&link, |panel| panel.lines.is_empty()).await?;
                assert!(!link.utility_action(crate::play::UtilityAction::ClearOldestMessage));
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "chat clear test thread panicked")?
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn bevy_chat_guild_member(&self) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.chat.guild_selected = true;
        mailbox.chat.guild = oteryn_session::GuildRoomState::Member {
            guild_id: [1; 16],
            rank: 1,
            motd: String::new(),
        };
    }
}

#[path = "../chat_dialog.rs"]
mod native_composer;
