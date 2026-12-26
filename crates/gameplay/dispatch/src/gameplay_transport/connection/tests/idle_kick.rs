//! IDLEKICK: controlled server time through the production connection/router.
use super::*;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::tutorial_notices::{TutorialNotice, decode_tutorial_notice};
use std::time::Duration;
use tokio::time::Instant;

struct IdleAuthority {
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
    now: Cell<Instant>,
    training: Cell<bool>,
    no_logout: Cell<bool>,
    exemptions_available: Cell<bool>,
    no_logout_reply: Cell<bool>,
    fight: Cell<bool>,
    unknown: Cell<bool>,
    logouts: Cell<usize>,
    recovered_refusals: Cell<usize>,
    logout_notice_revision: Cell<u64>,
    steps: Cell<usize>,
}

impl IdleAuthority {
    fn new(now: Instant) -> Self {
        Self {
            commands: Default::default(),
            now: Cell::new(now),
            training: Cell::new(false),
            no_logout: Cell::new(false),
            exemptions_available: Cell::new(true),
            no_logout_reply: Cell::new(false),
            fight: Cell::new(false),
            unknown: Cell::new(false),
            logouts: Cell::new(0),
            recovered_refusals: Cell::new(0),
            logout_notice_revision: Cell::new(0),
            steps: Cell::new(0),
        }
    }
}

impl FreshAdmissionAuthority for IdleAuthority {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }
    fn gameplay_idle_now(&self) -> Instant {
        self.now.get()
    }
    async fn gameplay_idle_exemptions(&self, _: AdmittedSession) -> Option<(bool, bool)> {
        self.exemptions_available
            .get()
            .then(|| (self.training.get(), self.no_logout.get()))
    }
    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }
    async fn step(&self, _: ExactActorRef, _: StepDirection) -> StepOutcome {
        self.steps.set(self.steps.get() + 1);
        StepOutcome::rejected()
    }
    async fn observe_combat_state(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<ActorCombatState> {
        Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        })
    }

    async fn prey_command_detailed(
        &self,
        _: AdmittedSession,
        _: u64,
        bytes: &[u8],
    ) -> crate::gameplay_transport::prey::PreyWireResult {
        use oteryn_protocol_oteryn::{prey, refusal_detail::RefusalDetail};
        assert_eq!(
            prey::decode_request(bytes),
            Ok(prey::Request::ListReroll { slot: 3 })
        );
        Err(RefusalDetail::SlotLocked)
    }
    async fn logout(&self, admitted: AdmittedSession) -> LogoutReply {
        self.logout_notice_revision
            .set(admitted.continuity.tutorial_revision);
        self.logouts.set(self.logouts.get() + 1);
        for _ in 0..self.recovered_refusals.get() {
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
        }
        if self.unknown.get() {
            LogoutReply::Unknown
        } else if self.no_logout_reply.get() {
            LogoutReply::NoLogout
        } else if self.fight.get() {
            LogoutReply::Result(LogoutResult::InFight { retry_after_ms: 1 })
        } else {
            LogoutReply::Result(LogoutResult::Accepted)
        }
    }
}

struct Client {
    generation: u64,
    stream: DuplexStream,
    frames: super::super::super::tcp_tls::FrameReader,
    probes: u64,
    warnings: usize,
    sequence: u64,
    result: Option<(CommandStatus, Vec<u8>)>,
}

impl Client {
    async fn receive(&mut self) -> Result<MessageType, Box<dyn Error>> {
        let frame = self.frames.next(&mut self.stream).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            self.probes += 1;
            self.stream
                .write_all(&framed(&ack(self.generation, self.probes)))
                .await?;
        }
        if envelope.message_type() == MessageType::StateDelta {
            let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
            assert_eq!(delta.domain_id, 23);
            let notice = decode_tutorial_notice(delta.payload).map_err(|e| format!("{e:?}"))?;
            assert_eq!(notice, TutorialNotice::StatusText("There was no variation in your behaviour for 15 minutes. You will be disconnected in one minute if there is no change in your actions until then.".into()));
            self.warnings += 1;
            assert!(envelope.server_sequence() > self.sequence);
            self.sequence = envelope.server_sequence();
            assert_eq!(delta.new_revision, self.warnings as u64);
        }
        if envelope.message_type() == MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
            self.result = Some((result.status, result.payload.to_vec()));
        }
        Ok(envelope.message_type())
    }

    async fn until(&mut self, kind: MessageType) -> Result<(), Box<dyn Error>> {
        while self.receive().await? != kind {}
        Ok(())
    }

    async fn tick(&mut self) -> Result<(), Box<dyn Error>> {
        self.until(MessageType::LivenessProbe).await
    }
}

async fn scenario(
    notices: bool,
    body: impl AsyncFnOnce(&mut Client, &IdleAuthority, Instant) -> Result<(), Box<dyn Error>>,
) -> Result<ConnectionEnd, Box<dyn Error>> {
    scenario_from(
        SessionContinuity::FRESH,
        if notices { &[31] } else { &[] },
        Instant::now(),
        true,
        body,
    )
    .await
}

async fn scenario_from(
    continuity: SessionContinuity,
    caps: &[u32],
    origin: Instant,
    exemptions_available: bool,
    body: impl AsyncFnOnce(&mut Client, &IdleAuthority, Instant) -> Result<(), Box<dyn Error>>,
) -> Result<ConnectionEnd, Box<dyn Error>> {
    let authority = IdleAuthority::new(origin);
    authority.exemptions_available.set(exemptions_available);
    let base = authority.now.get();
    let mut admitted = positioned()?;
    admitted.continuity = continuity;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &crate::gameplay_transport::prey::offered(BUNDLE_WORLD_OFFERED_CAPABILITIES, true),
        caps,
    )
    .ok_or("capabilities")?;
    let (mut server, stream) = tokio::io::duplex(1 << 16);
    let serving = async {
        let end = serve_admitted(
            &mut server,
            admitted,
            &authority,
            LivenessPolicy {
                // Gameplay time is controlled separately. Keep transport ticks apart so
                // a loaded shared runner cannot queue multiple probes before the client
                // advances the semantic clock or changes an exemption.
                interval: Duration::from_secs(1),
                missed_limit: 10,
            },
        )
        .await;
        drop(server);
        end
    };
    let client = async {
        let mut client = Client {
            generation: admitted.continuity.connection_generation,
            stream,
            frames: Default::default(),
            probes: 0,
            warnings: 0,
            sequence: 0,
            result: None,
        };
        client.until(MessageType::SnapshotCommit).await?;
        body(&mut client, &authority, base).await
    };
    // Keep the client and real connection driven on one thread, as the production tests do.
    let mut serving = std::pin::pin!(serving);
    let mut client = std::pin::pin!(client);
    let (mut ended, mut done) = (None, None);
    let (end, result) = std::future::poll_fn(|cx| {
        if ended.is_none()
            && let std::task::Poll::Ready(end) = serving.as_mut().poll(cx)
        {
            ended = Some(end);
        }
        if done.is_none()
            && let std::task::Poll::Ready(result) = client.as_mut().poll(cx)
        {
            done = Some(result);
        }
        if ended.is_some() && done.is_some() {
            std::task::Poll::Ready((
                ended.take().expect("connection ended"),
                done.take().expect("client ended"),
            ))
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    result?;
    Ok(end)
}

/// A logout whose release met a busy holder, retried it and committed was parked and run again
/// on its ended session: the connection closed without the logout result.
#[test]
fn a_logout_that_recovered_from_a_busy_holder_writes_its_result_once() -> Result<(), Box<dyn Error>>
{
    use oteryn_protocol_oteryn::logout;
    run(async {
        let end = scenario_from(
            SessionContinuity::FRESH,
            &[logout::CAPABILITY_LOGOUT_V1],
            Instant::now(),
            true,
            async |client, owner, _| {
                owner.recovered_refusals.set(1);
                let intent = oteryn_protocol_oteryn::encode_client_command(
                    client.generation,
                    &oteryn_protocol_oteryn::ClientCommandValue {
                        command_id: 1,
                        command_type: logout::COMMAND_TYPE_LOGOUT_INTENT,
                        payload: &logout::encode_logout_intent(),
                    },
                )?;
                client.stream.write_all(&framed(&intent)).await?;
                client.until(MessageType::CommandResult).await?;
                let (status, payload) = client.result.take().ok_or("logout result")?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    logout::decode_logout_result(&payload).map_err(|e| format!("{e:?}"))?,
                    LogoutResult::Accepted
                );
                assert_eq!(owner.logouts.get(), 1);
                Ok(())
            },
        )
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_unavailable_exemptions_defer_setup_and_tick_without_resetting_deadline()
-> Result<(), Box<dyn Error>> {
    run(async {
        let end = scenario_from(
            SessionContinuity::FRESH,
            &[31],
            Instant::now(),
            false,
            async |client, owner, base| {
                // Snapshot setup and liveness continue even without exemption facts.
                client.tick().await?;
                assert_eq!((client.warnings, owner.logouts.get()), (0, 0));
                owner.exemptions_available.set(true);
                client.tick().await?;
                owner.exemptions_available.set(false);
                owner.now.set(base + Duration::from_secs(960));
                client.tick().await?;
                assert_eq!((client.warnings, owner.logouts.get()), (0, 0));
                // Recovery re-evaluates the retained deadline, rather than refreshing it.
                owner.exemptions_available.set(true);
                assert_eq!(client.receive().await?, MessageType::StateDelta);
                assert!(client.receive().await.is_err());
                assert_eq!((client.warnings, owner.logouts.get()), (1, 1));
                assert_eq!(owner.logout_notice_revision.get(), 1);
                Ok(())
            },
        )
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_warning_once_at_fifteen_ping_does_not_reset_removal_at_sixteen()
-> Result<(), Box<dyn Error>> {
    run(async {
        let end = scenario(true, async |client, owner, base| {
            owner.now.set(base + Duration::from_secs(899));
            client.tick().await?;
            assert_eq!(client.warnings, 0);
            owner.now.set(base + Duration::from_secs(900));
            client.tick().await?;
            assert_eq!(client.warnings, 1);
            owner.now.set(base + Duration::from_secs(959));
            client.tick().await?;
            client.tick().await?;
            assert_eq!((client.warnings, owner.logouts.get()), (1, 0));
            owner.now.set(base + Duration::from_secs(960));
            assert!(client.receive().await.is_err());
            assert_eq!((client.warnings, owner.logouts.get()), (1, 1));
            Ok(())
        })
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_activity_resets_and_rearms_warning_through_dispatch() -> Result<(), Box<dyn Error>> {
    run(async {
        let end = scenario(true, async |client, owner, base| {
            owner.now.set(base + Duration::from_secs(905)); // coarse tick crosses 15
            client.tick().await?;
            assert_eq!(client.warnings, 1);
            owner.now.set(base + Duration::from_secs(930));
            client
                .stream
                .write_all(&framed(&command(1, 1, 1, StepDirection::East)))
                .await?;
            client.until(MessageType::CommandResult).await?;
            assert_eq!(owner.steps.get(), 1);
            owner.now.set(base + Duration::from_secs(960));
            client.tick().await?;
            assert_eq!(owner.logouts.get(), 0);
            owner.now.set(base + Duration::from_secs(1831));
            client.tick().await?;
            assert_eq!(client.warnings, 2);
            owner.now.set(base + Duration::from_secs(1860));
            client
                .stream
                .write_all(&framed(&command(1, 1, 1, StepDirection::East)))
                .await?;
            client.until(MessageType::CommandResult).await?;
            assert_eq!(owner.steps.get(), 1, "retained replay is not new activity");
            owner.now.set(base + Duration::from_secs(1890));
            assert!(client.receive().await.is_err());
            Ok(())
        })
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_training_suspends_then_starts_a_fresh_window() -> Result<(), Box<dyn Error>> {
    run(async {
        let end = scenario(true, async |client, owner, base| {
            owner.now.set(base + Duration::from_secs(899));
            owner.training.set(true);
            client.tick().await?;
            owner.now.set(base + Duration::from_secs(5000));
            client.tick().await?;
            assert_eq!((client.warnings, owner.logouts.get()), (0, 0));
            owner.training.set(false);
            client.tick().await?;
            owner.now.set(base + Duration::from_secs(5899));
            client.tick().await?;
            assert_eq!(client.warnings, 0);
            owner.now.set(base + Duration::from_secs(5900));
            client.tick().await?;
            assert_eq!(client.warnings, 1);
            owner.now.set(base + Duration::from_secs(5960));
            assert!(client.receive().await.is_err());
            Ok(())
        })
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_no_logout_and_fight_refusal_preserve_the_expired_timer() -> Result<(), Box<dyn Error>>
{
    run(async {
        let end = scenario(true, async |client, owner, base| {
            owner.no_logout.set(true);
            owner.now.set(base + Duration::from_secs(1000));
            client.tick().await?;
            client.tick().await?;
            assert_eq!((client.warnings, owner.logouts.get()), (0, 0));
            owner.fight.set(true);
            owner.no_logout.set(false);
            client.tick().await?;
            assert_eq!((client.warnings, owner.logouts.get()), (1, 1));
            owner.fight.set(false);
            owner.no_logout_reply.set(true);
            client.tick().await?;
            assert_eq!((client.warnings, owner.logouts.get()), (1, 2));
            owner.no_logout_reply.set(false);
            assert!(client.receive().await.is_err());
            assert_eq!((client.warnings, owner.logouts.get()), (1, 3));
            Ok(())
        })
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_without_notice_capability_still_logs_out_and_unknown_reconciles()
-> Result<(), Box<dyn Error>> {
    run(async {
        for unknown in [false, true] {
            let end = scenario(false, async |client, owner, base| {
                owner.unknown.set(unknown);
                owner.now.set(base + Duration::from_secs(900));
                client.tick().await?;
                assert_eq!(client.warnings, 0);
                owner.now.set(base + Duration::from_secs(960));
                assert!(client.receive().await.is_err());
                assert_eq!((client.warnings, owner.logouts.get()), (0, 1));
                Ok(())
            })
            .await?;
            assert!(if unknown {
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_))
            } else {
                matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_))
            });
        }
        Ok(())
    })
}

#[test]
fn idle_kick_reconnect_preserves_deadline_and_does_not_repeat_warning() -> Result<(), Box<dyn Error>>
{
    run(async {
        let origin = Cell::new(Instant::now());
        let end = scenario(true, async |client, owner, base| {
            origin.set(base);
            owner.now.set(base + Duration::from_secs(900));
            client.tick().await?;
            assert_eq!(client.warnings, 1);
            client.stream.shutdown().await?;
            Ok(())
        })
        .await?;
        let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else {
            return Err("expected disconnected session".into());
        };
        let mut continuity = admitted.continuity;
        continuity.connection_generation += 1;
        let end = scenario_from(
            continuity,
            &[31],
            origin.get(),
            true,
            async |client, owner, base| {
                owner.now.set(base + Duration::from_secs(959));
                client.tick().await?;
                assert_eq!((client.warnings, owner.logouts.get()), (0, 0));
                owner.now.set(base + Duration::from_secs(960));
                assert!(client.receive().await.is_err());
                assert_eq!((client.warnings, owner.logouts.get()), (0, 1));
                Ok(())
            },
        )
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_classification_excludes_queries_and_status_polling() {
    use super::super::gameplay_idle::meaningful;
    use oteryn_protocol_oteryn::ClientCommandView;
    for (kind, payload, expected) in [
        (1, &[8, 1][..], true),
        (1, &[][..], false),
        (2, &[][..], false),
        (3, &[][..], false),
        (7, &[][..], false),
        (8, &[][..], false),
        (10, &[][..], false),
        (9, &[][..], false),
        (12, &[][..], false),
        (25, &[][..], false),
        (31, &[][..], false),
        (32, &[][..], false),
        (
            oteryn_protocol_oteryn::daily_reward::COMMAND_TYPE_DAILY_REWARD_CLAIM,
            &[][..],
            true,
        ),
        (
            oteryn_protocol_oteryn::daily_reward::COMMAND_TYPE_DAILY_REWARD_CLAIM,
            &[255][..],
            false,
        ),
        (40, &[][..], false),
        (45, &[][..], false),
        (56, &[][..], false),
        (60, &[][..], false),
        (66, &[][..], false),
        (68, &[][..], false),
        (73, &[][..], false),
        (93, &[][..], false),
        (97, &[][..], false),
        (33, &[][..], false),
        (
            oteryn_protocol_oteryn::daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY,
            &[][..],
            false,
        ),
        (69, &[][..], false),
        (78, &[][..], false),
        (98, &[][..], false),
        (14, &[][..], false),
        (21, &[][..], false),
        (22, &[][..], false),
        (41, &[][..], false),
        (46, &[][..], false),
        (50, &[][..], false),
        (57, &[][..], false),
        (61, &[][..], false),
        (64, &[][..], false),
        (67, &[8, 2][..], false),
        (67, &[8, 3][..], true),
        (72, &[][..], false),
        (77, &[][..], false),
        (81, &[][..], false),
        (
            oteryn_protocol_oteryn::personal_map_marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY,
            &[][..],
            false,
        ),
        (1000, &[][..], false),
    ] {
        assert_eq!(
            meaningful(
                ClientCommandView {
                    command_id: 1,
                    command_type: kind,
                    payload
                },
                &SelectedCapabilities::NONE
            ),
            expected,
            "command {kind}"
        );
    }
}

#[test]
fn idle_kick_queries_unknown_and_malformed_input_do_not_extend_deadline()
-> Result<(), Box<dyn Error>> {
    run(async {
        let end = scenario(true, async |client, owner, base| {
            owner.now.set(base + Duration::from_secs(900));
            client.tick().await?;
            assert_eq!(client.warnings, 1);
            owner.now.set(base + Duration::from_secs(930));
            for (id, kind) in [
                (1, 1),
                (2, 12),
                (3, 14),
                (
                    4,
                    oteryn_protocol_oteryn::daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY,
                ),
                (5, 67),
                (6, 69),
                (7, 78),
                (8, 98),
                (9, 1000),
                (10, 33),
            ] {
                let frame = oteryn_protocol_oteryn::encode_client_command(
                    1,
                    &oteryn_protocol_oteryn::ClientCommandValue {
                        command_id: id,
                        command_type: kind,
                        payload: &[],
                    },
                )?;
                client.stream.write_all(&framed(&frame)).await?;
                client.until(MessageType::CommandResult).await?;
            }
            assert_eq!(owner.steps.get(), 0);
            owner.now.set(base + Duration::from_secs(960));
            assert!(client.receive().await.is_err());
            assert_eq!((client.warnings, owner.logouts.get()), (1, 1));
            Ok(())
        })
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        Ok(())
    })
}

#[test]
fn idle_kick_refused_combat_and_prey_preserve_warning_and_deadline() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(refused_combat_and_prey()).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "idle refusal scenario panicked")??;
    Ok(())
}

async fn refused_combat_and_prey() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{ClientCommandValue, attack, encode_client_command};
    tokio::time::pause();
    let limited = u64::from(attack::MAX_ATTACK_TARGET_CHANGES_PER_SECOND) + 1;
    for caps in [&[6, 17, 31][..], &[6, 17, 31, 66, 140, 744][..]] {
        let end = scenario_from(
            SessionContinuity::FRESH,
            caps,
            Instant::now(),
            true,
            async |client, owner, base| {
                owner.now.set(base + Duration::from_secs(900));
                client.tick().await?;
                assert_eq!(client.warnings, 1);
                owner.now.set(base + Duration::from_secs(930));
                let target =
                    attack::encode_attack_target_intent(None).map_err(|e| format!("{e:?}"))?;
                for id in 1..=limited {
                    let frame = encode_client_command(
                        client.generation,
                        &ClientCommandValue {
                            command_id: id,
                            command_type: attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                            payload: if id == limited { &target } else { &[255] },
                        },
                    )?;
                    client.stream.write_all(&framed(&frame)).await?;
                    client.until(MessageType::CommandResult).await?;
                }
                use oteryn_protocol_oteryn::refusal_detail::{
                    RefusalDetail, split_command_refusal_detail,
                };
                let (status, bytes) = client.result.take().ok_or("target reply")?;
                assert_eq!(status, CommandStatus::Rejected);
                assert_eq!(
                    split_command_refusal_detail(&bytes).map_err(|e| format!("{e:?}"))?,
                    (
                        &[][..],
                        caps.contains(&744).then_some(RefusalDetail::RateLimited)
                    )
                );
                if caps.contains(&140) {
                    let request = oteryn_protocol_oteryn::prey::encode_request(
                        &oteryn_protocol_oteryn::prey::Request::ListReroll { slot: 3 },
                    )
                    .map_err(|e| format!("{e:?}"))?;
                    let frame = encode_client_command(
                        client.generation,
                        &ClientCommandValue {
                            command_id: limited + 1,
                            command_type: oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY,
                            payload: &request,
                        },
                    )?;
                    client.stream.write_all(&framed(&frame)).await?;
                    client.until(MessageType::CommandResult).await?;
                    let (status, bytes) = client.result.take().ok_or("Prey reply")?;
                    assert_eq!(status, CommandStatus::Rejected);
                    assert_eq!(
                        split_command_refusal_detail(&bytes).map_err(|e| format!("{e:?}"))?,
                        (&[][..], Some(RefusalDetail::SlotLocked))
                    );
                }
                owner.now.set(base + Duration::from_secs(960));
                assert!(client.receive().await.is_err());
                assert_eq!((client.warnings, owner.logouts.get()), (1, 1));
                Ok(())
            },
        )
        .await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
    }
    Ok(())
}
