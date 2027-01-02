use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::chat_private_channel::{
    ChatChannelList, ChatDisposition, ChatIntent, ChatLine, ChatOutcome, ChatRoomSet,
    InvitedChannel, PrivateChannelIntent, PrivateChannelLine,
};
use oteryn_client_ui::chat_private_channel::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Peer {
    commands: Arc<Mutex<Vec<ChatIntent>>>,
    list: ChatChannelList,
    lines: Vec<ChatLine>,
    extras: oteryn_client_ui::chat::ChatExtras,
    events: Vec<SessionEvent>,
}

impl Stepper for Peer {
    fn chat_extras(&self) -> oteryn_client_ui::chat::ChatExtras {
        self.extras.clone()
    }
    fn chat_private_state(&self) -> (bool, Option<ChatChannelList>) {
        (true, Some(self.list.clone()))
    }
    fn chat_state(&self) -> Option<(ChatRoomSet, Vec<ChatLine>)> {
        Some((ChatRoomSet::default(), self.lines.clone()))
    }
    async fn chat_public(&mut self, intent: &ChatIntent) -> Result<ChatOutcome, SessionError> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(intent.clone());
        match intent {
            ChatIntent::PrivateChannel(PrivateChannelIntent::Create) => {
                self.list.own_channel = Some(100)
            }
            ChatIntent::PrivateChannel(PrivateChannelIntent::Say { channel_id, text }) => self
                .lines
                .push(ChatLine::PrivateChannel(PrivateChannelLine {
                    channel_id: *channel_id,
                    speaker_name: "Player One".into(),
                    text: text.clone(),
                })),
            ChatIntent::PrivateChannel(PrivateChannelIntent::Leave { .. }) => {
                self.list.invited.clear()
            }
            ChatIntent::PrivateChannel(_) => {}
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
        std::mem::take(&mut self.events)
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
    predicate: impl Fn(&oteryn_client_ui::chat_private_channel::ChatPanel) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if predicate(&link.chat_private_panel()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn delayed_private_channel_create_after_refresh_retains_newest_membership_once() -> Result<(), Error>
{
    // audit row L13-230
    let (link, mut incoming, outbox) = play_channel();
    let mut peer = Peer {
        commands: Arc::new(Mutex::new(vec![])),
        list: ChatChannelList {
            invited: vec![InvitedChannel {
                channel_id: 101,
                owner_name: "VIP".into(),
            }],
            ..Default::default()
        },
        lines: vec![],
        extras: Default::default(),
        events: vec![],
    };
    outbox.chat_private_publish(&peer);
    link.chat_private_request(Intent::Create);
    let crate::combat_input::PlayCommand::ChatPublic(intent) = incoming.try_recv()? else {
        return Err("create command".into());
    };
    assert_eq!(
        intent,
        ChatIntent::PrivateChannel(PrivateChannelIntent::Create)
    );
    peer.list.own_channel = Some(200);
    peer.extras.participants = Some(vec![(200, vec!["VIP".into(), "Newest".into()])]);
    outbox.chat_private_publish(&peer);
    outbox.chat_extras_publish(&peer);
    let refused = ChatOutcome {
        command_id: 1,
        status: CommandStatus::Rejected,
        disposition: ChatDisposition::Rejected,
        wait_seconds: 0,
        result_server_sequence: 1,
    };
    assert!(outbox.chat_private_result(&intent, &refused));
    let panel = link.chat_private_panel();
    assert_eq!(
        panel.list.as_ref().and_then(|list| list.own_channel),
        Some(200)
    );
    assert!(!panel_text(&panel).contains("refused"));
    assert_eq!(
        panel
            .list
            .as_ref()
            .into_iter()
            .flat_map(|list| &list.invited)
            .filter(|channel| channel.channel_id == 101)
            .count(),
        1
    );
    Ok(())
}

#[test]
fn private_channel_commands_and_live_state_reach_the_chat_panel() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let commands = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    events: Vec::new(),
                    extras: Default::default(),
                    commands: Arc::clone(&commands),
                    list: ChatChannelList {
                        invited: vec![InvitedChannel {
                            channel_id: 101,
                            owner_name: "Friend".into(),
                        }],
                        ..Default::default()
                    },
                    lines: vec![ChatLine::PrivateChannel(PrivateChannelLine {
                        channel_id: 101,
                        speaker_name: "Friend".into(),
                        text: "welcome".into(),
                    })],
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                wait_for(&link, |panel| panel.selected).await?;
                assert!(panel_text(&link.chat_private_panel()).contains("Friend: welcome"));
                link.chat_private_select(101);
                link.chat_private_request(Intent::Join);
                wait_for(&link, |panel| !panel.pending).await?;
                link.chat_private_text("hello channel".into());
                link.chat_private_request(Intent::Send);
                wait_for(&link, |panel| {
                    !panel.pending && panel_text(panel).contains("Player One: hello channel")
                })
                .await?;
                link.chat_private_request(Intent::Create);
                wait_for(&link, |panel| {
                    !panel.pending
                        && panel
                            .list
                            .as_ref()
                            .is_some_and(|list| list.own_channel == Some(100))
                })
                .await?;
                link.chat_private_name("Guest".into());
                link.chat_private_request(Intent::Invite);
                wait_for(&link, |panel| !panel.pending).await?;
                link.chat_private_request(Intent::Exclude);
                wait_for(&link, |panel| !panel.pending).await?;
                link.chat_private_request(Intent::Leave);
                wait_for(&link, |panel| !panel.pending && panel.channel == Some(100)).await?;
                link.chat_private_request(Intent::List);
                wait_for(&link, |panel| !panel.pending).await?;
                assert_eq!(
                    *commands.lock().unwrap_or_else(PoisonError::into_inner),
                    vec![
                        ChatIntent::PrivateChannel(PrivateChannelIntent::Join { channel_id: 101 }),
                        ChatIntent::PrivateChannel(PrivateChannelIntent::Say {
                            channel_id: 101,
                            text: "hello channel".into()
                        }),
                        ChatIntent::PrivateChannel(PrivateChannelIntent::Create),
                        ChatIntent::PrivateChannel(PrivateChannelIntent::Invite {
                            name: "Guest".into()
                        }),
                        ChatIntent::PrivateChannel(PrivateChannelIntent::Exclude {
                            name: "Guest".into()
                        }),
                        ChatIntent::PrivateChannel(PrivateChannelIntent::Leave { channel_id: 101 }),
                        ChatIntent::PrivateChannel(PrivateChannelIntent::List),
                    ]
                );
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "private chat UI test thread panicked")?
}

#[test]
fn activity_handoff_restarts_chat_extension_cursors() -> Result<(), Error> {
    use oteryn_client_ui::chat::{ChannelTab, ChatExtras};
    use oteryn_client_ui::chat_channel_participants::{NoticeKind, NoticeLine};
    let (link, mut incoming, outbox) = play_channel();
    outbox.chat_initialize(true);
    crate::play::mailbox::lock(&link.mailbox)
        .chat
        .console
        .filters
        .auto_private_tabs = true;
    let mut peer = Peer {
        commands: Arc::new(Mutex::new(Vec::new())),
        list: ChatChannelList {
            own_channel: Some(100),
            ..Default::default()
        },
        lines: vec![ChatLine::Private {
            speaker_name: "Source".into(),
            text: "hello".into(),
        }],
        events: Vec::new(),
        extras: ChatExtras {
            recipients: Some(vec![None]),
            sequences: Some(vec![Some(20)]),
            joined: Some(vec![100]),
            participants: Some(vec![(100, vec!["Source".into()])]),
            notices: Some(vec![NoticeLine {
                serial: 20,
                channel_id: 100,
                kind: NoticeKind::Joined,
                name: "Source".into(),
            }]),
        },
    };
    let mut held = Vec::new();
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    assert!(
        link.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Conversation("Source".into()))
    );
    assert!(
        link.chat_panel()
            .console
            .channels
            .contains(&ChannelTab::Private(100))
    );
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, STATE_DOMAIN_ACTIVITY_SCOPE, encode_activity_scope,
    };
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut successor = id;
    successor[15] = 2;
    let payload = encode_activity_scope(&ActivityScopeSnapshot {
        handoff: id,
        source_session: id,
        session: successor,
        scope: ActivityScope::Instance {
            world: id,
            instance: id,
        },
        scope_generation: 1,
        connection_generation: 1,
        lease_generation: 2,
        selection: vec![7, 80, 117, 493, 494, 495, 496, 497],
        requires_ack: false,
    })
    .map_err(|e| format!("{e:?}"))?;
    outbox.push(vec![oteryn_session::SessionEvent::GatedSnapshotReplaced(
        oteryn_session::AppliedDelta {
            server_sequence: 3,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::GatedSnapshot {
                domain_id: STATE_DOMAIN_ACTIVITY_SCOPE,
                snapshot_type: 1,
                revision: 1,
                payload,
            },
        },
    )]);
    // The destination installs a fresh log. Its first list replacement removes the old tab.
    peer.list = ChatChannelList::default();
    outbox.chat_private_publish(&peer);
    peer.list.own_channel = Some(100);
    peer.lines = vec![ChatLine::Private {
        speaker_name: "Destination".into(),
        text: "hello".into(),
    }];
    peer.extras.sequences = Some(vec![Some(1)]);
    peer.extras.participants = Some(vec![(100, vec!["Destination".into()])]);
    peer.extras.notices = Some(vec![NoticeLine {
        serial: 1,
        channel_id: 100,
        kind: NoticeKind::Joined,
        name: "Destination".into(),
    }]);
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    let panel = link.chat_panel();
    assert!(
        panel
            .console
            .channels
            .contains(&ChannelTab::Conversation("Destination".into()))
    );
    assert!(panel.console.channels.contains(&ChannelTab::Private(100)));
    assert_eq!(
        panel.console.channel_notices,
        peer.extras.notices.clone().ok_or("notices")?
    );
    // Draining cancelled source commands must not reset the destination cursors a second time.
    assert_eq!(
        outbox.death_command(&mut incoming),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    );
    // Republishing the destination does not duplicate notices or reopen a deliberately closed tab.
    link.chat_open_conversation("Destination");
    link.chat_close_current();
    let channels = link.chat_panel().console.channels;
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    assert_eq!(link.chat_panel().console.channels, channels);
    assert_eq!(link.chat_panel().console.channel_notices.len(), 1);
    Ok(())
}

#[test]
fn successful_private_send_clears_only_the_submitted_draft() -> Result<(), Error> {
    for (draft, disposition, expected) in [
        ("hello", ChatDisposition::Ok, ""),
        ("next message", ChatDisposition::Ok, "next message"),
        ("hello", ChatDisposition::Rejected, "hello"),
    ] {
        let (link, mut commands, outbox) = play_channel();
        {
            let mut m = crate::play::mailbox::lock(&link.mailbox);
            m.chat_private.selected = true;
            m.chat_private.channel = Some(100);
            m.chat_private.text = "hello".into();
        }
        link.chat_private_request(Intent::Send);
        let crate::combat_input::PlayCommand::ChatPublic(intent) = commands.try_recv()? else {
            return Err("missing private send".into());
        };
        link.chat_private_text(draft.into());
        assert!(outbox.chat_private_result(
            &intent,
            &ChatOutcome {
                command_id: 1,
                status: CommandStatus::Accepted,
                disposition,
                wait_seconds: 0,
                result_server_sequence: 1
            },
        ));
        assert_eq!(link.chat_private_panel().text, expected);
    }
    Ok(())
}

#[path = "../native.rs"]
mod native_controls;

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_vip_owned_channel(&self) {
        self.chat_private_publish(&Peer {
            commands: Default::default(),
            list: ChatChannelList {
                own_channel: Some(100),
                ..Default::default()
            },
            lines: Vec::new(),
            events: Vec::new(),
            extras: Default::default(),
        });
    }
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_publish_conversation(&self, line: ChatLine) {
        use oteryn_client_ui::chat::ChatExtras;

        let mut peer = Peer {
            commands: Default::default(),
            list: Default::default(),
            lines: Vec::new(),
            extras: ChatExtras {
                sequences: Some(Vec::new()),
                ..Default::default()
            },
            events: Vec::new(),
        };
        let mut held = Vec::new();
        // These fixtures are about the option that opens a tab for each private message.
        crate::play::mailbox::lock(&self.0)
            .chat
            .console
            .filters
            .auto_private_tabs = true;
        crate::play::session_stepper::publish(&mut peer, self, &mut held);
        peer.lines.push(line.clone());
        peer.extras.sequences = Some(vec![Some(1)]);
        peer.events
            .push(SessionEvent::ChatLine(oteryn_session::AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: line,
            }));
        crate::play::session_stepper::publish(&mut peer, self, &mut held);
    }
}

#[test]
fn participant_notice_marks_an_unselected_private_channel_unread() {
    use oteryn_client_ui::chat::{ChannelTab, ChatExtras, ConsoleTab};
    use oteryn_client_ui::chat_channel_participants::{NoticeKind, NoticeLine};

    let (link, _incoming, outbox) = play_channel();
    let mut peer = Peer {
        commands: Default::default(),
        list: ChatChannelList {
            own_channel: Some(100),
            ..Default::default()
        },
        lines: Vec::new(),
        events: Vec::new(),
        extras: ChatExtras {
            joined: Some(vec![100]),
            ..Default::default()
        },
    };
    let tab = ChannelTab::Private(100);
    let mut held = Vec::new();
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    assert!(link.chat_panel().console.channels.contains(&tab));

    crate::play::mailbox::lock(&link.mailbox)
        .chat
        .console
        .filters
        .join_leave = false;
    peer.extras.notices = Some(vec![NoticeLine {
        serial: 1,
        channel_id: 100,
        kind: NoticeKind::Joined,
        name: "Aurelia".into(),
    }]);
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    assert!(!link.chat_panel().console.tab_unread(Some(&tab)));

    crate::play::mailbox::lock(&link.mailbox)
        .chat
        .console
        .filters
        .join_leave = true;
    peer.extras.notices = Some(vec![NoticeLine {
        serial: 2,
        channel_id: 100,
        kind: NoticeKind::Joined,
        name: "Cipfried".into(),
    }]);
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    assert!(link.chat_panel().console.tab_unread(Some(&tab)));
    link.chat_channel_cycle(true);
    assert_eq!(link.chat_panel().console.current, Some(tab.clone()));
    link.chat_console_tab(ConsoleTab::All);
    crate::play::session_stepper::publish(&mut peer, &outbox, &mut held);
    assert!(!link.chat_panel().console.tab_unread(Some(&tab)));
}

#[test]
fn private_channel_join_and_create_refusals_reach_the_chat_transcript() -> Result<(), Error> {
    use oteryn_client_ui::chat::ChannelEntry;
    for (entry, disposition, expected) in [
        (
            ChannelEntry::Own(100),
            ChatDisposition::NotInvited,
            "You are not invited to this channel",
        ),
        (
            ChannelEntry::CreateOwn,
            ChatDisposition::NotAllowed,
            "Premium is required to create a private channel",
        ),
    ] {
        let (link, mut commands, outbox) = play_channel();
        outbox.chat_initialize(true);
        {
            let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
            mailbox.chat_private.selected = true;
            mailbox.chat_private.channel = Some(100);
        }
        link.chat_open_entry(&entry);
        let crate::combat_input::PlayCommand::ChatPublic(intent) = commands.try_recv()? else {
            return Err("missing private channel command".into());
        };
        assert!(outbox.chat_private_result(
            &intent,
            &ChatOutcome {
                command_id: 1,
                status: CommandStatus::Accepted,
                disposition,
                wait_seconds: 0,
                result_server_sequence: 1,
            },
        ));
        // The line above the chat input shows it.
        let feedback = link.chat_panel().feedback.unwrap_or_default();
        assert!(
            feedback.contains(expected),
            "{expected} missing in {feedback:?}"
        );
    }
    Ok(())
}

#[test]
fn a_refused_leave_or_room_close_reaches_the_chat_feedback() {
    let (link, _incoming, outbox) = play_channel();
    let refused = ChatOutcome {
        command_id: 1,
        status: CommandStatus::Rejected,
        disposition: ChatDisposition::Rejected,
        wait_seconds: 0,
        result_server_sequence: 1,
    };
    let leave = ChatIntent::PrivateChannel(PrivateChannelIntent::Leave { channel_id: 7 });
    assert!(outbox.chat_private_result(&leave, &refused));
    assert_eq!(
        link.chat_panel().feedback.as_deref(),
        Some("The server rejected the private-channel command")
    );
    let close = ChatIntent::CloseRoom(oteryn_session::ChatRoom::Help);
    outbox.chat_public_result(&close, &refused);
    assert_eq!(
        link.chat_panel().feedback.as_deref(),
        Some("The server rejected the chat command")
    );
}

/// "Create/Open own" with an own channel joins it: the server refuses a second one.
#[test]
fn the_own_channel_is_opened_instead_of_created_again() -> Result<(), Error> {
    use crate::play::{feature_0080_chat_private_channel::view::form, mailbox::lock};
    for (own, expected) in [
        (Some(100), PrivateChannelIntent::Join { channel_id: 100 }),
        (None, PrivateChannelIntent::Create),
    ] {
        let (link, mut commands, _outbox) = play_channel();
        let submit = form(&link).submit;
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.chat_private.selected = true;
            mailbox.chat_private.list = Some(ChatChannelList {
                public_rooms: ChatRoomSet::default(),
                own_channel: own,
                invited: Vec::new(),
            });
            submit(&mut mailbox, &link.commands, 0, Vec::new());
        }
        let sent = commands.try_recv()?;
        assert!(
            matches!(
                &sent,
                crate::combat_input::PlayCommand::ChatPublic(ChatIntent::PrivateChannel(intent))
                    if *intent == expected
            ),
            "{sent:?}"
        );
    }
    Ok(())
}
