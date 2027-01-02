use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::chat_public_channels::{
    ChatDisposition, ChatIntent, ChatLine, ChatOutcome, ChatRoom, ChatRoomSet,
};
use oteryn_client_ui::chat_public_channels::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Peer {
    commands: Arc<Mutex<Vec<ChatIntent>>>,
    rooms: ChatRoomSet,
    lines: Vec<ChatLine>,
}

impl Stepper for Peer {
    fn chat_public_selected(&self) -> bool {
        true
    }
    fn chat_state(&self) -> Option<(ChatRoomSet, Vec<ChatLine>)> {
        Some((self.rooms, self.lines.clone()))
    }
    async fn chat_public(&mut self, intent: &ChatIntent) -> Result<ChatOutcome, SessionError> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(intent.clone());
        match intent {
            ChatIntent::OpenRoom(room) => self.rooms.insert(*room),
            ChatIntent::CloseRoom(room) => self.rooms.remove(*room),
            ChatIntent::Room { room, text } => self.lines.push(ChatLine::Room {
                room: *room,
                speaker_name: "Player One".into(),
                text: text.clone(),
            }),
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
    predicate: impl Fn(&oteryn_client_ui::chat_public_channels::ChatPanel) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if predicate(&link.chat_public_panel()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn public_channel_commands_leave_the_outbox_and_server_state_updates_the_panel() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let commands = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    commands: Arc::clone(&commands),
                    rooms: ChatRoomSet::default(),
                    lines: vec![ChatLine::Room {
                        room: ChatRoom::World,
                        speaker_name: "Other Player".into(),
                        text: "welcome".into(),
                    }],
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                wait_for(&link, |panel| panel.selected).await?;
                // The names of the rooms are off by default, as in OTClient.
                assert!(
                    panel_text(&link.chat_public_panel())
                        .lines()
                        .any(|line| line == "Other Player: welcome")
                );
                crate::play::mailbox::lock(&link.mailbox)
                    .chat_public
                    .console
                    .presentation
                    .mode_labels = true;
                let event = oteryn_input_actions::NormalizedInputEvent::Key {
                    code: oteryn_input_actions::KeyCode::new(6)?,
                    state: oteryn_input_actions::ButtonState::Pressed,
                    modifiers: oteryn_input_actions::Modifiers::one(
                        oteryn_input_actions::Modifier::Control,
                    ),
                    repeat: false,
                };
                assert!(link.chat_public_input(&[event]));
                assert!(link.chat_public_panel().open);
                assert!(
                    panel_text(&link.chat_public_panel()).contains("[World] Other Player: welcome")
                );
                link.chat_public_request(Intent::Open(ChatRoom::Tutor));
                wait_for(&link, |panel| panel.rooms.contains(ChatRoom::Tutor)).await?;
                link.chat_public_text("hello tutors".into());
                link.chat_public_request(Intent::Send(ChatRoom::Tutor));
                wait_for(&link, |panel| {
                    panel.lines.iter().any(|line| {
                        matches!(
                            line,
                            ChatLine::Room {
                                room: ChatRoom::Tutor,
                                ..
                            }
                        )
                    })
                })
                .await?;
                assert!(
                    panel_text(&link.chat_public_panel())
                        .contains("[Tutor] Player One: hello tutors")
                );
                link.chat_public_request(Intent::Close(ChatRoom::Tutor));
                wait_for(&link, |panel| {
                    !panel.pending && !panel.rooms.contains(ChatRoom::Tutor)
                })
                .await?;
                assert!(matches!(
                    commands
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .first(),
                    Some(ChatIntent::OpenRoom(ChatRoom::Tutor))
                ));
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "public chat UI test thread panicked")?
}

#[test]
fn refused_public_channel_open_shows_reason_in_chat_console() -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::chat::ChannelEntry;

    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, Some((ChatRoomSet::default(), Vec::new())));

    link.chat_open_entry(&ChannelEntry::Room(ChatRoom::Tutor));
    let PlayCommand::ChatPublic(intent) = commands.try_recv()? else {
        return Err("expected public channel open command".into());
    };
    assert_eq!(intent, ChatIntent::OpenRoom(ChatRoom::Tutor));
    outbox.chat_public_result(
        &intent,
        &ChatOutcome {
            command_id: 1,
            status: CommandStatus::Accepted,
            disposition: ChatDisposition::NotAllowed,
            wait_seconds: 0,
            result_server_sequence: 1,
        },
    );

    let chat = link.chat_panel();
    assert!(chat.console.focus.is_none());
    assert!(chat.console.current.is_none());
    assert_eq!(
        chat.feedback.as_deref(),
        Some("You are not allowed in this room")
    );
    Ok(())
}

#[test]
fn a_late_result_keeps_the_notice_of_the_channel_that_closed() -> Result<(), Error> {
    use oteryn_client_ui::chat::{ChannelEntry, Mode};

    let notice = "The channel closed. Unsent text was discarded.";
    // The line went to Local Chat, to the player Bob or to the room that closed afterwards.
    for (line, disposition, refusal) in [
        ("hello", ChatDisposition::Ok, ""),
        (
            "hello",
            ChatDisposition::Muted,
            " Wait 9 seconds before speaking",
        ),
        ("*Bob* hi", ChatDisposition::Ok, ""),
        (
            "*Bob* hi",
            ChatDisposition::NotOnline,
            " The named player is not online",
        ),
        ("room", ChatDisposition::Ok, ""),
        (
            "room",
            ChatDisposition::RoomNotOpen,
            " Open the room before speaking",
        ),
    ] {
        let (link, mut commands, outbox) = play_channel();
        let mut rooms = ChatRoomSet::default();
        rooms.insert(ChatRoom::Help);
        outbox.chat_initialize(true);
        outbox.chat_public_initialize(true, Some((rooms, Vec::new())));
        let help = ChannelEntry::Room(ChatRoom::Help);
        if line == "room" {
            link.chat_open_entry(&help);
        }
        link.chat_text(line.into());
        link.chat_request(Mode::Say, "");
        assert!(link.chat_panel().pending, "{line}");
        let sent =
            std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
                crate::combat_input::PlayCommand::ChatPublic(intent) => Some(intent),
                _ => None,
            });
        let intent = sent.ok_or("nothing was sent")?;
        link.chat_open_entry(&help);
        outbox.chat_public_state(ChatRoomSet::default(), Vec::new());
        let outcome = ChatOutcome {
            command_id: 1,
            status: CommandStatus::Accepted,
            disposition,
            wait_seconds: 9,
            result_server_sequence: 1,
        };
        outbox.chat_result(&intent, &outcome);
        let chat = link.chat_panel();
        assert!(!chat.pending);
        assert_eq!(chat.feedback, Some(format!("{notice}{refusal}")), "{line}");
    }
    Ok(())
}
