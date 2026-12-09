use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
type Error = Box<dyn std::error::Error + Send + Sync>;
type Exchange = (u32, Vec<u8>, CommandStatus, Vec<u8>);
struct Script {
    entries: Mutex<VecDeque<Exchange>>,
    release: tokio::sync::Semaphore,
}
struct Peer {
    exchanges: Arc<Script>,
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(
            capability,
            wire::CAPABILITY_GUILD_WAR_V1 | wire::CAPABILITY_GUILD_WAR_ESCROW_V1
        )
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        // The test releases the transport result only after observing pending.
        self.exchanges
            .release
            .acquire()
            .await
            .map_err(|_| SessionError::SessionUnusable)?
            .forget();
        let (kind, payload, status, reply) = self
            .exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!(command.capability, 103);
        assert_eq!(command.kind, kind);
        assert_eq!(command.payload, payload);
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: reply,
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
async fn ready(link: &PlayLink) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !link.guild_war_panel().selected || link.guild_war_panel().pending {
            tokio::task::yield_now().await;
        }
    })
    .await
    .checked()?;
    Ok(())
}
async fn send(
    link: &PlayLink,
    exchanges: &Arc<Script>,
    intent: Intent,
    kind: u32,
    payload: Vec<u8>,
    status: CommandStatus,
    reply: Vec<u8>,
) -> Result<(), Error> {
    exchanges
        .entries
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back((kind, payload, status, reply));
    link.guild_war_request(intent);
    assert!(link.guild_war_panel().pending);
    let draft = link.guild_war_panel().fields;
    link.guild_war_edit(0, "changed".into());
    assert_eq!(link.guild_war_panel().fields, draft);
    // A second click before a response must not produce another command.
    link.guild_war_request(intent);
    exchanges.release.add_permits(1);
    ready(link).await.checked()?;
    assert!(
        exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}
use oteryn_client_runtime::guild_war as wire;
use oteryn_client_ui::guild_war::Intent;

#[test]
fn f2g_guild_war_v1_panel_does_not_enqueue_extensions() {
    let (link, mut commands, _) = play_channel();
    crate::play::mailbox::lock(&link.mailbox)
        .properties
        .guild_war
        .selected = true;
    for (index, value) in ["01010101010170018001010101010101", "100", "7", "100"]
        .into_iter()
        .enumerate()
    {
        link.guild_war_edit(index, value.into());
    }
    for intent in [Intent::Declare, Intent::Refuse, Intent::Cancel] {
        link.guild_war_request(intent);
        assert!(commands.try_recv().is_err(), "V1 queued {intent:?}");
        assert!(!link.guild_war_panel().pending);
    }
    link.guild_war_request(Intent::Accept);
    assert!(commands.try_recv().is_ok());
}

#[test]
fn pc02_guild_war_scenario() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async {
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (link, mut incoming, outbox) = play_channel();
                    link.guild_war_request(Intent::Declare);
                    assert!(!link.guild_war_panel().pending);
                    assert!(incoming.try_recv().is_err());
                    let task = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        incoming,
                        outbox.clone(),
                    ));
                    ready(&link).await.checked()?;
                    let event = oteryn_input_actions::NormalizedInputEvent::Key {
                        code: oteryn_input_actions::KeyCode::new(26).checked()?,
                        state: oteryn_input_actions::ButtonState::Pressed,
                        modifiers: oteryn_input_actions::Modifiers::one(
                            oteryn_input_actions::Modifier::Control,
                        )
                        .with(oteryn_input_actions::Modifier::Alt),
                        repeat: false,
                    };
                    assert!(link.guild_war_input(&[event]));
                    assert!(link.guild_war_panel().open);
                    let fields = ["01010101010170018001010101010101", "100", "7"];
                    let mut id = [1; 16];
                    id[6] = 0x70;
                    id[8] = 0x80;
                    for (i, value) in fields.iter().enumerate() {
                        link.guild_war_edit(i, (*value).into());
                    }
                    let declaration = wire::GuildWarIntent::Declare {
                        opponent: id,
                        frag_limit: 100,
                        duration_days: 7,
                    };
                    let declared = wire::encode_guild_war_intent(&declaration).checked()?;
                    assert_eq!(
                        wire::decode_guild_war_intent(&declared).checked()?,
                        declaration
                    );
                    let reply = wire::encode_guild_war_result(&wire::GuildWarResult {
                        code: 1,
                        war: id,
                        stakes: None,
                    })
                    .checked()?;
                    send(
                        &link,
                        &exchanges,
                        Intent::Declare,
                        119,
                        declared,
                        CommandStatus::Accepted,
                        reply.clone(),
                    )
                    .await
                    .checked()?;
                    assert!(link.guild_war_panel().summary.contains(fields[0]));
                    link.guild_war_edit(3, wire::MAX_GUILD_WAR_STAKE.to_string());
                    let staked =
                        wire::encode_guild_war_intent(&wire::GuildWarIntent::DeclareStaked {
                            opponent: id,
                            frag_limit: 100,
                            duration_days: 7,
                            stake_gold: wire::MAX_GUILD_WAR_STAKE,
                        })
                        .checked()?;
                    for (intent, payload) in [
                        (Intent::Declare, staked),
                        (
                            Intent::Refuse,
                            wire::encode_guild_war_intent(&wire::GuildWarIntent::Refuse {
                                war: id,
                            })
                            .checked()?,
                        ),
                        (
                            Intent::Cancel,
                            wire::encode_guild_war_intent(&wire::GuildWarIntent::Cancel {
                                war: id,
                            })
                            .checked()?,
                        ),
                    ] {
                        send(
                            &link,
                            &exchanges,
                            intent,
                            119,
                            payload,
                            CommandStatus::Accepted,
                            reply.clone(),
                        )
                        .await
                        .checked()?;
                    }
                    let intent = Intent::Accept;
                    let payload =
                        wire::encode_guild_war_intent(&wire::GuildWarIntent::Accept { war: id })
                            .checked()?;
                    send(
                        &link,
                        &exchanges,
                        intent,
                        119,
                        payload.clone(),
                        CommandStatus::Accepted,
                        reply.clone(),
                    )
                    .await
                    .checked()?;
                    let refusal = wire::encode_guild_war_result(&wire::GuildWarResult {
                        code: 2,
                        war: id,
                        stakes: None,
                    })
                    .checked()?;
                    send(
                        &link,
                        &exchanges,
                        intent,
                        119,
                        payload.clone(),
                        CommandStatus::Accepted,
                        refusal,
                    )
                    .await
                    .checked()?;
                    assert!(link.guild_war_panel().feedback.contains("refused"));
                    let reconnect_payload = payload.clone();
                    let reconnect_reply = reply.clone();
                    let valid_first = fields[0];
                    let summary = link.guild_war_panel().summary;
                    assert!(!summary.is_empty());
                    send(
                        &link,
                        &exchanges,
                        intent,
                        119,
                        payload.clone(),
                        CommandStatus::Rejected,
                        vec![],
                    )
                    .await
                    .checked()?;
                    assert!(link.guild_war_panel().feedback.contains("refused"));
                    assert_eq!(link.guild_war_panel().summary, summary);
                    send(
                        &link,
                        &exchanges,
                        intent,
                        119,
                        payload.clone(),
                        CommandStatus::Accepted,
                        vec![255],
                    )
                    .await
                    .checked()?;
                    assert!(link.guild_war_panel().feedback.contains("Invalid"));
                    assert_eq!(link.guild_war_panel().summary, summary);
                    send(
                        &link,
                        &exchanges,
                        intent,
                        119,
                        payload,
                        CommandStatus::DuplicateReplay,
                        reply,
                    )
                    .await
                    .checked()?;
                    assert_eq!(link.guild_war_panel().summary, summary);
                    link.guild_war_edit(0, "invalid".into());
                    link.guild_war_request(intent);
                    assert!(!link.guild_war_panel().pending);
                    assert!(
                        link.guild_war_panel().feedback.contains("valid")
                            || link.guild_war_panel().feedback.contains("numeric")
                    );
                    link.guild_war_edit(0, valid_first.into());
                    // An unexpected transport end while a request is in flight resets every session field.
                    link.guild_war_request(intent);
                    assert!(link.guild_war_panel().pending);
                    exchanges.release.add_permits(1);
                    task.await.checked()?;
                    let ended = link.guild_war_panel();
                    assert!(!ended.pending && !ended.selected && !ended.open);
                    assert!(ended.summary.is_empty());
                    assert!(ended.fields.iter().all(String::is_empty));
                    assert!(ended.feedback.contains("ended"));
                    link.guild_war_request(intent);
                    assert!(!link.guild_war_panel().pending);
                    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
                    let reconnected = PlayLink {
                        owns_session: true,
                        commands,
                        mailbox: Arc::clone(&link.mailbox),
                    };
                    let reconnect = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        receiver,
                        outbox,
                    ));
                    ready(&reconnected).await.checked()?;
                    let fresh = reconnected.guild_war_panel();
                    assert!(!fresh.open && !fresh.pending);
                    assert!(fresh.summary.is_empty() && fresh.fields.iter().all(String::is_empty));
                    for (index, value) in fields.into_iter().enumerate() {
                        reconnected.guild_war_edit(index, value.into());
                    }
                    send(
                        &reconnected,
                        &exchanges,
                        intent,
                        119,
                        reconnect_payload,
                        CommandStatus::Accepted,
                        reconnect_reply,
                    )
                    .await
                    .checked()?;
                    assert!(!reconnected.guild_war_panel().summary.is_empty());
                    drop(reconnected);
                    reconnect.await.checked()?;
                    Ok::<(), Error>(())
                })
                .checked()?
                .checked()?;
            Ok(())
        })
        .checked()?
        .join()
        .map_err(|_| "scenario thread failed")
        .checked()?
}
trait Checked<T> {
    fn checked(self) -> Result<T, Error>;
}
impl<T, E: std::fmt::Debug> Checked<T> for Result<T, E> {
    fn checked(self) -> Result<T, Error> {
        self.map_err(|error| format!("{error:?}").into())
    }
}

#[test]
fn guild_war_declarations_enforce_server_limits() {
    for (frags, days, error) in [
        ("9", "7", Some("Enter a valid frag limit (10–1000)")),
        ("1001", "180", Some("Enter a valid frag limit (10–1000)")),
        ("10", "6", Some("Enter a valid duration in days (7–180)")),
        ("1000", "181", Some("Enter a valid duration in days (7–180)")),
        ("10", "7", None),
        ("1000", "180", None),
    ] {
        let (link, mut commands, _) = play_channel();
        crate::play::mailbox::lock(&link.mailbox)
            .properties
            .guild_war
            .selected = true;
        for (index, value) in ["01010101010170018001010101010101", frags, days]
            .into_iter()
            .enumerate()
        {
            link.guild_war_edit(index, value.into());
        }
        link.guild_war_request(Intent::Declare);
        let panel = link.guild_war_panel();
        assert_eq!(
            commands.try_recv().is_ok(),
            error.is_none(),
            "{frags}/{days}"
        );
        assert_eq!(panel.pending, error.is_none());
        if let Some(message) = error {
            assert_eq!(panel.feedback, message);
        }
    }
}
