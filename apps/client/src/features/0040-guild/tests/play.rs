use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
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
struct Peer {
    member: bool,
    login_member: bool,
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 7 | 36 | 40)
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
            GuildCommand::Query(query) => {
                let bytes =
                    guild::encode_guild_query(query).map_err(|_| SessionError::SessionUnusable)?;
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
    .await?;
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
                    link.guild_request(Intent::Leave);
                    ready(&link, "No guild").await?;
                    assert!(link.guild_panel().roster.is_empty());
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
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let runtime = oteryn_client_runtime::ClientRuntime::new()?;
        runtime.block_on(async {
            let (first, incoming, outbox) = play_channel();
            let first_task = tokio::spawn(run_session(Peer { member: false, login_member: false }, incoming, outbox));
            ready(&first, "No guild").await?;
            first.guild_request(Intent::Join(id()));
            drop(first);
            first_task.await?;
            let (recovered, incoming, outbox) = play_channel();
            let recovered_task = tokio::spawn(run_session(Peer { member: true, login_member: true }, incoming, outbox));
            ready(&recovered, "Alice").await?;
            let panel = recovered.guild_panel();
            assert_eq!(panel.own.as_ref().map(|own| own.guild), Some(id()));
            assert!(panel.invitations.is_empty());
            assert_eq!(panel.roster.iter().map(|member| member.name.as_str()).collect::<Vec<_>>(), ["Alice"]);
            drop(recovered);
            recovered_task.await?;
            Ok::<(), Error>(())
        })?
    })?.join().map_err(|_| "guild recovery test thread panicked")?
}
