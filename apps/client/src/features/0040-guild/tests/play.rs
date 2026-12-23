use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::guild::guild::activity::{
    self, ActivityCursor, ActivityEntry, ActivityKind, ActivityPage,
};
use oteryn_client_runtime::guild::{GuildCommand, GuildReply, guild};
use oteryn_client_ui::guild::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::Duration;
type Error = Box<dyn std::error::Error + Send + Sync>;
fn id() -> [u8; 16] {
    let mut id = [7; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}
/// A full page headed by a rank change, then the founding. Only a full page can be continued.
fn history(before: Option<ActivityCursor>) -> ActivityPage {
    let entry = |occurred_at_ms, kind, rank: Option<u8>| ActivityEntry {
        occurred_at_ms,
        event: id(),
        kind,
        actor: "Alice".into(),
        target: "Bryn".into(),
        previous_rank: rank.map(|_| 3),
        rank,
    };
    let newest = 1_798_000_000_000;
    let oldest_shown = newest + 1 - activity::ACTIVITY_PAGE_ENTRIES as u64;
    let next = ActivityCursor {
        guild: id(),
        occurred_at_ms: oldest_shown,
        event: id(),
    };
    let Some(before) = before else {
        let mut entries = vec![entry(newest, ActivityKind::RankChanged, Some(2))];
        entries.extend(
            (oldest_shown..newest)
                .rev()
                .map(|at| entry(at, ActivityKind::Invited, None)),
        );
        return ActivityPage {
            guild: id(),
            entries,
            next: Some(next),
        };
    };
    assert_eq!(before, next);
    ActivityPage {
        guild: id(),
        entries: vec![entry(1_797_000_000_000, ActivityKind::Founded, None)],
        next: None,
    }
}
struct Peer {
    member: bool,
    login_member: bool,
    close_after_leave: bool,
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 7 | 36 | 40 | 657 | 763)
    }
    fn guild_chat_state(&self) -> oteryn_session::GuildRoomState {
        if self.login_member {
            oteryn_session::GuildRoomState::Member {
                guild_id: id(),
                rank: 1,
                motd: "Login".into(),
            }
        } else {
            oteryn_session::GuildRoomState::Absent
        }
    }

    fn guild_selected(&self) -> bool {
        true
    }
    async fn guild(&mut self, command: &GuildCommand) -> Result<GuildReply, SessionError> {
        match command {
            GuildCommand::GuestRooms | GuildCommand::GuestEdit { .. } => {
                Err(SessionError::SessionUnusable)
            }
            GuildCommand::Activity(query) => {
                let bytes = activity::encode_activity_query(query)
                    .map_err(|_| SessionError::SessionUnusable)?;
                let query = activity::decode_activity_query(&bytes)
                    .map_err(|_| SessionError::SessionUnusable)?;
                let bytes = activity::encode_activity_page(&history(query.before))
                    .map_err(|_| SessionError::SessionUnusable)?;
                Ok(GuildReply::Activity {
                    before: query.before,
                    result: Some(
                        activity::decode_activity_page(&bytes)
                            .map_err(|_| SessionError::SessionUnusable)?,
                    ),
                })
            }
            GuildCommand::Query(_) | GuildCommand::ChatOwn => {
                let query = match command {
                    GuildCommand::Query(query) => *query,
                    _ => guild::GuildQuery::Own,
                };
                if self.close_after_leave && !self.member {
                    assert_eq!(query, guild::GuildQuery::Own);
                    return Err(SessionError::SessionUnusable);
                }
                let bytes =
                    guild::encode_guild_query(&query).map_err(|_| SessionError::SessionUnusable)?;
                let decoded =
                    guild::decode_guild_query(&bytes).map_err(|_| SessionError::SessionUnusable)?;
                let result = match decoded {
                    guild::GuildQuery::Own => {
                        guild::GuildQueryResult::Own(self.member.then(|| guild::GuildSummary {
                            guild: id(),
                            name: "Guild Name".into(),
                            state: 1,
                            revision: 3,
                            own_rank: 1,
                            title: "".into(),
                            message: "".into(),
                            ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
                        }))
                    }
                    guild::GuildQuery::Roster { guild, .. } => guild::GuildQueryResult::Roster {
                        guild,
                        revision: 3,
                        members: vec![guild::GuildMember {
                            channel: None,
                            character: id(),
                            name: "Alice".into(),
                            level: 3,
                            title: "Member".into(),
                        }],
                        next: None,
                    },
                    guild::GuildQuery::Invitations => {
                        guild::GuildQueryResult::Invitations(if self.member {
                            vec![]
                        } else {
                            vec![guild::GuildInvitation {
                                guild: id(),
                                name: "Guild Name invitation".into(),
                                expires_at_unix_ms: 1000,
                            }]
                        })
                    }
                };
                let reply = guild::encode_guild_query_result(&result)
                    .map_err(|_| SessionError::SessionUnusable)?;
                Ok(GuildReply::Query {
                    status: CommandStatus::Accepted,
                    result: Some(
                        guild::decode_guild_query_result(&reply)
                            .map_err(|_| SessionError::SessionUnusable)?,
                    ),
                })
            }
            GuildCommand::SetMessage(edit) => {
                let bytes = guild::encode_guild_text_intent(edit).map_err(|_| SessionError::SessionUnusable)?;
                let edit = guild::decode_guild_text_intent(&bytes).map_err(|_| SessionError::SessionUnusable)?;
                Ok(GuildReply::Intent {
                    status: CommandStatus::Accepted,
                    result: Some(guild::GuildIntentResult {
                        code: if self.member { 2 } else { 13 }, guild: edit.guild, revision: Some(edit.expected_revision),
                    }),
                })
            }
            GuildCommand::Intent(intent) => {
                let bytes = guild::encode_guild_intent(intent)
                    .map_err(|_| SessionError::SessionUnusable)?;
                match guild::decode_guild_intent(&bytes)
                    .map_err(|_| SessionError::SessionUnusable)?
                {
                    guild::GuildIntent::Join { .. } => self.member = true,
                    guild::GuildIntent::Leave { .. } => self.member = false,
                    _ => {}
                }
                let value = guild::GuildIntentResult {
                    code: 1,
                    guild: id(),
                    revision: Some(4),
                };
                let reply = guild::encode_guild_intent_result(&value)
                    .map_err(|_| SessionError::SessionUnusable)?;
                Ok(GuildReply::Intent {
                    status: CommandStatus::Accepted,
                    result: Some(
                        guild::decode_guild_intent_result(&reply)
                            .map_err(|_| SessionError::SessionUnusable)?,
                    ),
                })
            }
        }
    }
    async fn serve(&mut self, d: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(d).await;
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
async fn ready(link: &PlayLink, text: &str) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let p = link.guild_panel();
            // Session initialization publishes the guild panel before the chat
            // room state and chat selection; wait for both before asserting.
            if p.selected && !p.pending && panel_text(&p).contains(text) && link.chat_panel().selected {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("no `{text}` in {}", panel_text(&link.guild_panel())))?;
    Ok(())
}
#[test]
fn guild_controls_use_real_codecs_and_apply_server_state() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                for login_member in [false, true] {
                    let (link, incoming, outbox) = play_channel();
                    let task = tokio::spawn(run_session(
                        Peer {
                            member: false,
                            login_member,
                            close_after_leave: false,
                        },
                        incoming,
                        outbox,
                    ));
                    ready(&link, "No guild").await?;
                    assert_eq!(oteryn_client_ui::chat_guild_room::available(&link.chat_panel()), login_member);
                    let key = oteryn_input_actions::KeyCode::new(10)?;
                    assert!(
                        link.guild_input(&[oteryn_input_actions::NormalizedInputEvent::Key {
                            code: key,
                            state: oteryn_input_actions::ButtonState::Pressed,
                            modifiers: oteryn_input_actions::Modifiers::one(
                                oteryn_input_actions::Modifier::Control
                            ),
                            repeat: false,
                        }])
                    );
                    ready(&link, "Guild Name invitation").await?;
                    assert!(!oteryn_client_ui::chat_guild_room::available(&link.chat_panel()));
                    link.guild_request(Intent::Join(id()));
                    assert!(link.guild_panel().open);
                    ready(&link, "Alice").await?;
                    assert!(oteryn_client_ui::chat_guild_room::available(
                        &link.chat_panel()
                    ));
                    link.guild_request(Intent::Invite("Bob".into()));
                    ready(&link, "accepted").await?;
                    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
                    let guild = ChannelEntry::Local(ChannelTab::Guild);
                    assert!(link.chat_dialog_entries().contains(&guild));
                    link.open_chat();
                    link.chat_open_entry(&guild);
                    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Guild));
                    assert!(link.chat_console_mirror());
                    link.chat_text("for the guild only".into());
                    link.guild_request(Intent::Leave);
                    ready(&link, "No guild").await?;
                    assert!(link.guild_panel().roster.is_empty());
                    assert_eq!(link.chat_panel().text, "");
                    link.chat_request(oteryn_client_ui::chat::Mode::Say, "");
                    assert!(!link.chat_panel().pending, "nothing was sent");
                    let console = link.chat_panel().console.clone();
                    assert!(!console.channels.contains(&oteryn_client_ui::chat::ChannelTab::Guild));
                    assert!(console.current.is_none() && console.mirror.is_none());
                    assert!(!oteryn_client_ui::chat_guild_room::available(
                        &link.chat_panel()
                    ));
                    assert!(!link.open_guild_chat());
                    drop(link);
                    task.await?;
                }
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Guild UI test thread panicked")?
}

#[test]
fn recovered_guild_membership_refreshes_own_invitations_and_roster_after_lost_reply()
-> Result<(), Error> {
    // audit row L04-008
    let (recovered, _incoming, outbox) = play_channel();
    outbox.guild_initialize(true);
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let mut peer = Peer {
        member: true,
        login_member: true,
        close_after_leave: false,
    };
    runtime.block_on(outbox.guild_run(
        &mut peer,
        &GuildCommand::Query(guild::GuildQuery::Own),
    ))??;
    let panel = recovered.guild_panel();
    assert_eq!(panel.own.as_ref().map(|own| own.guild), Some(id()));
    assert!(panel.invitations.is_empty());
    assert_eq!(
        panel
            .roster
            .iter()
            .map(|member| member.name.as_str())
            .collect::<Vec<_>>(),
        ["Alice"]
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_guild_message_answer_keeps_the_notice_of_a_channel_that_closed() -> Result<(), Error> {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
    use oteryn_session::{ChatRoom, ChatRoomSet};
    let notice = "The channel closed. Unsent text was discarded.";
    // The answer itself ends the Guild tab, or Help closes while the guild lives on.
    for (member, expected) in [
        (false, notice.to_owned()),
        (true, format!("{notice} Guild request refused by the server")),
    ] {
        let (link, _incoming, outbox) = play_channel();
        let mut peer = Peer {
            member: true,
            login_member: true,
            close_after_leave: false,
        };
        outbox.chat_initialize(true);
        outbox.guild_chat_publish(&peer);
        assert!(link.open_guild_chat());
        if member {
            let mut rooms = ChatRoomSet::default();
            rooms.insert(ChatRoom::Help);
            outbox.chat_public_initialize(true, Some((rooms, Vec::new())));
            link.chat_open_entry(&ChannelEntry::Room(ChatRoom::Help));
            outbox.chat_public_state(ChatRoomSet::default(), Vec::new());
        }
        peer.member = member;
        let edit = guild::GuildTextIntent {
            guild: id(),
            expected_revision: 3,
            edit: guild::GuildTextEdit::Message("News".into()),
        };
        outbox
            .guild_run(&mut peer, &GuildCommand::SetMessage(edit))
            .await?;
        let chat = link.chat_panel();
        assert!(!chat.pending);
        assert_eq!(chat.console.channels.contains(&ChannelTab::Guild), member);
        assert_eq!(chat.feedback, Some(expected));
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[tokio::test(start_paused = true)]
async fn guild_leave_survives_eof_during_own_refresh() -> Result<(), Error> {
    let (link, _, outbox) = play_channel();
    let mut peer = Peer {
        member: true,
        login_member: true,
        close_after_leave: true,
    };
    let command = GuildCommand::Intent(guild::GuildIntent::Leave { guild: id() });
    assert!(matches!(
        outbox.guild_run(&mut peer, &command).await,
        Err(SessionError::SessionUnusable)
    ));
    assert!(!peer.member);
    outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
    assert!(link.terminal_outcomes().contains("Guild action accepted"));
    Ok(())
}

#[test]
fn guild_panel_buttons_page_through_the_member_activity() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let peer = Peer {
                    member: true,
                    login_member: true,
                    close_after_leave: false,
                };
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(&link, "No guild").await?;
                link.open_guild();
                ready(&link, "Alice").await?;
                let form = crate::play::feature_0040_guild::view::form(&link);
                let press = |label: &str| {
                    let action = form.buttons.iter().position(|button| *button == label);
                    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
                    action.map(|action| {
                        (form.submit)(&mut mailbox, &link.commands, action, vec![String::new(); 3]);
                    })
                };
                press("Activity").ok_or("Activity button")?;
                ready(&link, "2026-12-23").await?;
                let shown = panel_text(&link.guild_panel());
                assert!(
                    shown.contains("Alice changed the rank of Bryn from Member to Vice Leader"),
                    "{shown}"
                );
                assert!(!shown.contains("founded the guild"));
                press("More activity").ok_or("More activity button")?;
                ready(&link, "Alice founded the guild").await?;
                let shown = panel_text(&link.guild_panel());
                assert!(shown.contains("changed the rank"), "{shown}");
                assert!(!shown.contains("Older guild activity"), "{shown}");
                drop(link);
                tokio::time::timeout(Duration::from_secs(3), task).await??;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Guild activity test thread panicked")?
}

#[test]
fn guild_form_captions_are_translated() -> Result<(), Error> {
    let (link, _, _) = play_channel();
    let form = crate::play::FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Guild")
        .ok_or("missing guild form")?;
    let view = link.feature_form_view(form);
    assert!(view.localized_captions);
    let polish = include_str!(
        "../../../../../../crates/client-ui/src/components/localization/locales/pl.json"
    );
    for caption in view.labels.iter().chain(view.buttons) {
        assert!(polish.contains(&format!("\"{caption}\": ")), "{caption}");
    }
    Ok(())
}
