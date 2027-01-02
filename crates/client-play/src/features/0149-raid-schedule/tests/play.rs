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
        capability == 149
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (kind, payload, status, reply) = self
            .exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!(command.capability, 149);
        assert_eq!(command.kind, kind);
        assert_eq!(command.payload, payload);
        self.exchanges
            .release
            .acquire()
            .await
            .map_err(|_| SessionError::SessionUnusable)?
            .forget();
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
        while !link.raid_schedule_panel().selected || link.raid_schedule_panel().pending {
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
    link.raid_schedule_request(intent);
    assert!(link.raid_schedule_panel().pending);
    let draft = link.raid_schedule_panel().fields;
    link.raid_schedule_edit(0, "changed".into());
    assert_eq!(link.raid_schedule_panel().fields, draft);
    // A second click before a response must not produce another command.
    link.raid_schedule_request(intent);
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
use oteryn_client_runtime::raid_schedule as wire;
use oteryn_client_ui::raid_schedule::Intent;

#[test]
fn finished_raid_is_not_shown_as_scheduled() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), refresh_finished_raid(false))
                        .await?
                })
        })?
        .join()
        .map_err(|_| "raid refresh thread failed")?
}

#[test]
fn raid_schedule_form_applies_negotiated_subscription_replies() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), refresh_finished_raid(true))
                        .await?
                })
        })?
        .join()
        .map_err(|_| "raid subscription thread failed")?
}

async fn refresh_finished_raid(notices: bool) -> Result<(), Error> {
    use crate::play::FeatureForm;
    use oteryn_session::test_support::wire as framing;
    use oteryn_session::{Admission, Session, read_frame, write_frame};

    use oteryn_session::test_support::wire::zones_nologout as messages;

    let mut caps = vec![wire::CAPABILITY_RAID_SCHEDULE_V1];
    if notices {
        caps.insert(0, messages::CAPABILITY_ZONES_NOLOGOUT_V1);
    }
    let caps = caps.as_slice();
    let (client, mut peer) = tokio::io::duplex(16 * 1024);
    let id = |marker| {
        let mut id = [marker; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let admission = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: framing::CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "raid-refresh-test",
            supported_capabilities: caps,
            deadline: Duration::from_secs(5),
        },
    );
    let (session, joined) = tokio::join!(admission, async {
        read_frame(&mut peer).await?;
        let accepted = framing::encode_server_accepted(&framing::ServerAcceptedValue {
            game_session_id: framing::GameSessionId::decode(&id(1))?,
            world_id: framing::WorldId::decode(&id(2))?,
            channel_id: framing::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?;
        write_frame(&mut peer, &accepted).await?;
        let spatial = framing::world_spatial::encode_world_spatial(
            &framing::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: framing::world_spatial::ActorPosition {
                    x: 100,
                    y: 0,
                    floor: 0,
                },
            },
        );
        let overlay = framing::world_object::encode_world_object_overlay_snapshot(&[]).checked()?;
        let mut domains = vec![
            framing::DomainSnapshot {
                domain_id: framing::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            framing::DomainSnapshot {
                domain_id: framing::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ];
        if notices {
            domains.push(framing::DomainSnapshot {
                domain_id: messages::STATE_DOMAIN_SERVER_MESSAGES,
                revision: 1,
                snapshot_type: 1,
                payload: messages::SERVER_MESSAGES_EMPTY_SNAPSHOT,
            });
        }
        domains.sort_by_key(|domain| domain.domain_id);
        for frame in framing::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Error>(())
    });
    joined?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    ready(&link).await?;

    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Raid schedule")
        .ok_or("missing raid schedule form")?;
    link.raid_schedule_open();
    assert_eq!(link.feature_form_view(form).localized_captions, notices);
    if notices {
        assert_eq!(
            link.feature_form_view(form).buttons,
            ["Refresh", "Disable raid announcements"]
        );
        for (sequence, enabled, button) in [
            (1, false, "Enable raid announcements"),
            (2, true, "Disable raid announcements"),
        ] {
            link.feature_form_submit(form, 1, Vec::new());
            let frame = read_frame(&mut peer).await?;
            let command = framing::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, wire::COMMAND_TYPE_RAID_SUBSCRIBE);
            assert_eq!(command.payload, [u8::from(enabled)]);
            assert_eq!(link.raid_schedule_panel().announcements, Some(!enabled));
            let reply = framing::encode_command_result(
                1,
                sequence,
                command.command_id,
                CommandStatus::Accepted,
                &[u8::from(enabled)],
            )?;
            write_frame(&mut peer, &reply).await?;
            ready(&link).await?;
            assert_eq!(link.feature_form_view(form).buttons, ["Refresh", button]);
        }
        // The panel shows the state the server confirms, not the one requested.
        link.feature_form_submit(form, 1, Vec::new());
        let frame = read_frame(&mut peer).await?;
        let command = framing::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.payload, [0]);
        let reply = framing::encode_command_result(
            1,
            3,
            command.command_id,
            CommandStatus::Accepted,
            &[1],
        )?;
        write_frame(&mut peer, &reply).await?;
        ready(&link).await?;
        assert_eq!(link.raid_schedule_panel().announcements, Some(true));
        assert_eq!(
            link.feature_form_view(form).buttons,
            ["Refresh", "Disable raid announcements"]
        );
    } else {
        assert_eq!(link.feature_form_view(form).buttons, ["Refresh"]);
        link.feature_form_submit(form, 1, Vec::new());
        assert!(!link.feature_form_view(form).pending);
    }
    link.feature_form_submit(form, 0, Vec::new());
    assert!(link.feature_form_view(form).pending);
    let frame = read_frame(&mut peer).await?;
    let query = framing::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(query.command_type, wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY);
    assert!(query.payload.is_empty());

    // W04's completed run retains its progress and can leave creatures alive.
    let finished = wire::encode_raid_schedule_state(&wire::RaidScheduleState {
        raid_key: "raid:badger".into(),
        running: false,
        committed_steps: 3,
        active_creatures: 2,
    })
    .checked()?;
    let reply = framing::encode_command_result(
        1,
        if notices { 4 } else { 1 },
        query.command_id,
        CommandStatus::Accepted,
        &finished,
    )?;
    write_frame(&mut peer, &reply).await?;
    ready(&link).await?;
    assert_eq!(
        link.feature_form_view(form).text,
        "Raid schedule\r\nraid:badger | Completed\r\nCommitted steps: 3 | Active creatures: 2\r\nRaid schedule updated",
    );
    drop(link);
    task.await?;
    Ok(())
}

#[test]
fn pc03_raid_schedule_scenario() -> Result<(), Error> {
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
                    link.raid_schedule_request(Intent::Query);
                    assert!(!link.raid_schedule_panel().pending);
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
                        code: oteryn_input_actions::KeyCode::new(14).checked()?,
                        state: oteryn_input_actions::ButtonState::Pressed,
                        modifiers: oteryn_input_actions::Modifiers::one(
                            oteryn_input_actions::Modifier::Control,
                        )
                        .with(oteryn_input_actions::Modifier::Alt),
                        repeat: false,
                    };
                    assert!(link.raid_schedule_input(&[event]));
                    assert!(link.raid_schedule_panel().open);
                    let fields = ["0", "50", "", ""];
                    for (i, value) in fields.iter().enumerate() {
                        link.raid_schedule_edit(i, (*value).into());
                    }
                    let intent = Intent::Query;
                    let payload = vec![];
                    let reply = wire::encode_raid_schedule_state(&wire::RaidScheduleState {
                        raid_key: "raid:badger".into(),
                        running: true,
                        committed_steps: 1,
                        active_creatures: 2,
                    })
                    .map_err(|e| format!("{e:?}"))?;
                    send(
                        &link,
                        &exchanges,
                        intent,
                        171,
                        payload.clone(),
                        CommandStatus::Accepted,
                        reply.clone(),
                    )
                    .await
                    .checked()?;
                    assert!(!link.raid_schedule_panel().summary.is_empty());
                    send(
                        &link,
                        &exchanges,
                        intent,
                        171,
                        vec![],
                        CommandStatus::Accepted,
                        vec![],
                    )
                    .await
                    .checked()?;
                    assert_eq!(
                        link.raid_schedule_panel().summary,
                        "No recorded raid firing"
                    );
                    send(
                        &link,
                        &exchanges,
                        intent,
                        171,
                        payload.clone(),
                        CommandStatus::Accepted,
                        reply.clone(),
                    )
                    .await
                    .checked()?;
                    let reconnect_payload = payload.clone();
                    let reconnect_reply = reply.clone();
                    let summary = link.raid_schedule_panel().summary;
                    assert!(!summary.is_empty());
                    send(
                        &link,
                        &exchanges,
                        intent,
                        171,
                        payload.clone(),
                        CommandStatus::Rejected,
                        vec![],
                    )
                    .await
                    .checked()?;
                    assert!(link.raid_schedule_panel().feedback.contains("refused"));
                    assert_eq!(link.raid_schedule_panel().summary, summary);
                    send(
                        &link,
                        &exchanges,
                        intent,
                        171,
                        payload.clone(),
                        CommandStatus::Accepted,
                        vec![255],
                    )
                    .await
                    .checked()?;
                    assert!(link.raid_schedule_panel().feedback.contains("Invalid"));
                    assert_eq!(link.raid_schedule_panel().summary, summary);
                    send(
                        &link,
                        &exchanges,
                        intent,
                        171,
                        payload,
                        CommandStatus::DuplicateReplay,
                        reply,
                    )
                    .await
                    .checked()?;
                    assert_eq!(link.raid_schedule_panel().summary, summary);
                    // An unexpected transport end while a request is in flight resets every session field.
                    // The scripted exchange holds the request at the peer until the assertion has run,
                    // then closing the release gate fails it as an unusable transport.
                    exchanges
                        .entries
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push_back((171, vec![], CommandStatus::Accepted, vec![]));
                    link.raid_schedule_request(intent);
                    assert!(link.raid_schedule_panel().pending);
                    exchanges.release.close();
                    task.await.checked()?;
                    let ended = link.raid_schedule_panel();
                    assert!(!ended.pending && !ended.selected && !ended.open);
                    assert!(ended.summary.is_empty());
                    assert!(ended.fields.iter().all(String::is_empty));
                    assert!(ended.feedback.contains("ended"));
                    link.raid_schedule_request(intent);
                    assert!(!link.raid_schedule_panel().pending);
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (reconnected, receiver, outbox) = play_channel();
                    let reconnect = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        receiver,
                        outbox,
                    ));
                    ready(&reconnected).await.checked()?;
                    let fresh = reconnected.raid_schedule_panel();
                    assert!(!fresh.open && !fresh.pending);
                    assert!(fresh.summary.is_empty() && fresh.fields.iter().all(String::is_empty));
                    for (index, value) in fields.into_iter().enumerate() {
                        reconnected.raid_schedule_edit(index, value.into());
                    }
                    send(
                        &reconnected,
                        &exchanges,
                        intent,
                        171,
                        reconnect_payload,
                        CommandStatus::Accepted,
                        reconnect_reply,
                    )
                    .await
                    .checked()?;
                    assert!(!reconnected.raid_schedule_panel().summary.is_empty());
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
