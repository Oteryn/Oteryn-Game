use super::*;

struct OptionsPeer {
    peer: Peer,
    handoff: bool,
    hold_map_marks: bool,
    probe: Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
    interrupt_mutation: Option<FeatureCommand>,
    wire: tokio::sync::mpsc::UnboundedSender<FeatureCommand>,
}

impl OptionsPeer {
    async fn reply(
        &mut self,
        command: &FeatureCommand,
        map_marks: bool,
    ) -> Result<GatedCommandResult, SessionError> {
        if !map_marks {
            return self.peer.feature(command).await;
        }
        let receipt = self
            .peer
            .receipt
            .as_mut()
            .ok_or(SessionError::SessionUnusable)?;
        let command_id = receipt.next_command_id;
        receipt.next_command_id += 1;
        Ok(GatedCommandResult {
            command_id,
            status: CommandStatus::Rejected,
            server_sequence: 1,
            payload: Vec::new(),
        })
    }
}

impl Stepper for OptionsPeer {
    async fn feature_exchange(
        &mut self,
        command: &FeatureCommand,
        stamp: Option<
            crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp,
        >,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<GatedCommandResult, SessionError> {
        let command_id = self.peer.next_id(command);
        fixture_proficiency_write(command, stamp, progress, command_id)?;
        let mut reply = self.feature(command).await?;
        reply.command_id = command_id;
        Ok(reply)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        (capability == 451 && self.hold_map_marks) || self.peer.feature_selected(capability)
    }
    fn game_session_id(&self) -> Option<[u8; 16]> {
        self.peer.game_session_id()
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let map_marks = (command.capability, command.kind) == (451, 741);
        let state = (command.capability, command.kind) == (448, 732);
        if (if self.hold_map_marks {
            map_marks
        } else {
            state
        }) && let Some((started, resume)) = self.probe.take()
        {
            let result = self.reply(command, map_marks).await?;
            started
                .send(())
                .map_err(|_| SessionError::SessionUnusable)?;
            resume.await.map_err(|_| SessionError::SessionUnusable)?;
            if self.handoff {
                self.peer
                    .receipt
                    .as_mut()
                    .ok_or(SessionError::SessionUnusable)?
                    .session = 9;
            }
            return Ok(result);
        }
        if map_marks {
            return self.reply(command, true).await;
        }
        if command.capability == 195 || (self.hold_map_marks && state) {
            self.wire
                .send(command.clone())
                .map_err(|_| SessionError::SessionUnusable)?;
        }
        if command.capability == 195 {
            if self.interrupt_mutation.as_ref() == Some(command) {
                self.interrupt_mutation = None;
                let receipt = self
                    .peer
                    .receipt
                    .as_mut()
                    .ok_or(SessionError::SessionUnusable)?;
                receipt.next_command_id += 1;
                receipt.session = 10;
                receipt.response = Some(LookupReply::Decoded(Reply::NotFound));
                return Err(SessionError::ActivityScopeChanged);
            }
            if GatedCommandResult::is_proficiency_mutation(command.kind) {
                return Ok(GatedCommandResult {
                    command_id: 42,
                    status: CommandStatus::Rejected,
                    server_sequence: 1,
                    payload: Vec::new(),
                });
            }
        }
        self.peer.feature(command).await
    }
    async fn step(&mut self, direction: StepDirection) -> Result<StepOutcome, SessionError> {
        self.peer.step(direction).await
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        self.peer.serve(duration).await
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        self.peer.drain()
    }
    async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
        self.peer.combat(command).await
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(Some(LogoutResult::InFight {
            retry_after_ms: 2_001,
        }))
    }
}

impl crate::play::Outbox {
    pub fn test_proficiency_options_surviving_admission(
        remember: bool,
        interrupted: Option<Submission>,
        preference_failure: bool,
        hold_map_marks: bool,
        forget: impl FnOnce(crate::play::PlayLink) -> TestResult<crate::play::PlayLink> + Send + 'static,
    ) -> TestResult {
        use crate::combat_input::{PlayCommand, ProficiencySubmission};
        use crate::play::{PlayEvent, feature_0195_weapon_proficiency::protocol::receipt};

        proficiency_recovery_thread(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async move {
                    tokio::time::timeout(Duration::from_secs(5), async move {
                        let character = format!("options-{remember}-{interrupted:?}-{preference_failure}-{hold_map_marks}");
                        let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                            .ok_or("receipt fixture WorldId")?;
                        let (link, commands, outbox) =
                            crate::play::PlayLink::admitted_play_channel(WORLD_A, &character);
                        link.house_world(WORLD_A);
                        let (started, probing) = tokio::sync::oneshot::channel();
                        let (release, resume) = tokio::sync::oneshot::channel();
                        let (wire, mut sent) = tokio::sync::mpsc::unbounded_channel();
                        let select = FeatureCommand {
                            capability: 195,
                            kind: 378,
                            payload: vec![0, 0, 1, 2, 0, 1],
                        };
                        let definition = std::num::NonZeroU32::new(258).ok_or("weapon definition")?;
                        let shaping_command = |operation: ModificationOperation| FeatureCommand {
                            capability: 195,
                            kind: operation.command_type(),
                            payload: ModificationRequest {
                                definition,
                                slot: 1,
                                operation,
                                expected_revision: 123,
                            }
                            .encode(),
                        };
                        let interrupt_mutation = interrupted.map(|kind| match kind {
                            Submission::Select => select.clone(),
                            Submission::Modify => shaping_command(ModificationOperation::Modify { level: 0 }),
                        });
                        let marker = FeatureCommand {
                            capability: 195,
                            kind: 660,
                            payload: vec![0; 4],
                        };
                        let queries = Arc::new(Mutex::new(Vec::new()));
                        let task = tokio::spawn(run_session(
                            OptionsPeer {
                                peer: Peer {
                                    paid: Arc::default(),
                                    receipt: Some(ReceiptPeer {
                                        probes: None,
                                        session: 1,
                                        next_command_id: 31,
                                        response: None,
                                        selected: true,
                                        queries: queries.clone(),
                                        ready: None,
                                    }),
                                },
                                handoff: !remember && !preference_failure,
                                hold_map_marks,
                                interrupt_mutation: interrupt_mutation.clone(),
                                probe: Some((started, resume)),
                                wire,
                            },
                            commands,
                            outbox.clone(),
                        ));
                        let old = FeatureCommand {
                            payload: vec![0, 0, 1, 2, 0, 0],
                            ..select.clone()
                        };
                        if !hold_map_marks {
                            link.commands
                                .send(ProficiencySubmission::queued(old, Some(receipt::submission_stamp())))
                                .map_err(|_| "queue old select")?;
                        }
                        probing.await?;
                        if hold_map_marks {
                            queue_shaping(&link);
                            link.commands
                                .send(PlayCommand::Feature(marker.clone()))
                                .map_err(|_| "queue catalogue barrier")?;
                        }
                        let link =
                            receipt::with_device_forget_fixture((world, character.clone()), || {
                                forget(link)
                            })?;
                        assert_eq!(link.logout_pending(), !preference_failure);
                        release.send(()).map_err(|_| "release placement probe")?;
                        if preference_failure {
                            assert!(!outbox.scope_waiting());
                        } else if remember {
                            loop {
                                if let Some(PlayEvent::LogoutRefused(result)) = link.poll() {
                                    assert!(matches!(result, Some(LogoutResult::InFight { .. })));
                                    break;
                                }
                                tokio::task::yield_now().await;
                            }
                        } else {
                            while !outbox.scope_waiting() {
                                tokio::task::yield_now().await;
                            }
                            assert!(!link.logout_pending());
                            link.scope_presented(receipt_session(9));
                            while outbox.scope_waiting() {
                                tokio::task::yield_now().await;
                            }
                            // The logout the player asked for goes out in the destination.
                            loop {
                                if let Some(PlayEvent::LogoutRefused(result)) = link.poll() {
                                    assert!(matches!(result, Some(LogoutResult::InFight { .. })));
                                    break;
                                }
                                tokio::task::yield_now().await;
                            }
                        }

                        if hold_map_marks {
                            let mut stale = Vec::new();
                            loop {
                                let command = sent.recv().await.ok_or("wire closed before barrier")?;
                                if command == marker {
                                    break;
                                }
                                stale.push((command.capability, command.kind));
                            }
                            assert!(stale.is_empty(), "queued submissions reached the wire: {stale:?}");
                        }

                        if let Some(command) = interrupt_mutation {
                            link.commands
                                .send(ProficiencySubmission::queued(command.clone(), Some(receipt::submission_stamp())))
                                .map_err(|_| "queue interrupted mutation")?;
                            assert_eq!(sent.recv().await.ok_or("interrupted mutation")?, command);
                            while !outbox.scope_waiting() {
                                tokio::task::yield_now().await;
                            }
                            link.scope_presented(receipt_session(10));
                            while outbox.scope_waiting() {
                                tokio::task::yield_now().await;
                            }
                        }

                        let shaping = [
                            ModificationOperation::Modify { level: 0 },
                            ModificationOperation::RankUp,
                            ModificationOperation::OrbRank,
                            ModificationOperation::ReshapeOffer,
                            ModificationOperation::ReshapeChoose { choice: Some(0) },
                            ModificationOperation::ReshapeChoose { choice: None },
                            ModificationOperation::Clear,
                        ].map(shaping_command);
                        let fresh: Vec<_> = std::iter::once(select).chain(shaping).collect();
                        for command in fresh.iter().chain(std::iter::once(&marker)) {
                            link.commands
                                .send(ProficiencySubmission::queued(command.clone(), Some(receipt::submission_stamp())))
                                .map_err(|_| "queue fresh command")?;
                        }
                        let mut mutations = Vec::new();
                        loop {
                            let command =
                                sent.recv().await.ok_or("wire closed before catalogue")?;
                            if command == marker {
                                break;
                            }
                            if command.capability == 195 {
                                mutations.push(command);
                            }
                        }
                        let lookups = queries.lock().map_err(|_| "receipt queries lock")?.clone();
                        if let Some(submission) = interrupted {
                            let session = if remember { 1 } else { 9 };
                            assert_eq!(
                                lookups,
                                [Request {
                                    actor_placement: [42; 16],
                                    original_session: oteryn_protocol_oteryn::GameSessionId::decode(
                                        &receipt_session(session),
                                    )?,
                                    original_command_id: std::num::NonZeroU64::new(33).ok_or("mutation id")?,
                                    submission,
                                }],
                                "the surviving admission must look up the interrupted post-forget mutation",
                            );
                        } else {
                            assert!(lookups.is_empty());
                        }
                        assert_eq!(mutations, fresh, "only fresh mutations must reach the wire");
                        drop(link);
                        task.await?;
                        let (lookups, _) = proficiency_readmit(
                            &character,
                            WORLD_A,
                            3,
                            LookupReply::Decoded(Reply::NotFound),
                        )
                        .await?;
                        assert!(
                            lookups.is_empty(),
                            "the pre-forget probe must leave no receipt"
                        );
                        Ok(())
                    })
                    .await?
                })
        })
    }
}

fn queue_shaping(link: &crate::play::PlayLink) {
    use crate::play::{
        feature_0195_weapon_proficiency::view::ProficiencyAction as Action, mailbox::lock,
    };
    use oteryn_client_runtime::weapon_proficiency_state::Slot;
    use oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel;

    let panel = WeaponProficiencyPanel {
        open: true,
        selected: true,
        state_selected: true,
        weapon: 258,
        slot: 1,
        catalogue: Some(catalogue()),
        shaping: Some(State {
            definition: 258,
            revision: 123,
            slots: [
                Some(Slot {
                    level: 0,
                    rank: 2,
                    current: "Attack +2".into(),
                    next: "Attack +3".into(),
                    maximum: "Attack +10".into(),
                    offers: vec!["Defence +2".into(), "Attack +3".into(), "Attack +4".into()],
                }),
                None,
            ],
            modify_dust: [250, 1000],
            rank_dust: [25; 10],
            reshape_dust: 100,
            clear_dust: 10,
            orbs: 1,
        }),
        ..Default::default()
    };
    for action in [
        Action::Modify(0),
        Action::Shape(Intent::RankUp),
        Action::Shape(Intent::OrbRank),
        Action::Shape(Intent::ReshapeOffer),
        Action::Shape(Intent::ReshapeChoose),
        Action::Shape(Intent::DeclineOffer),
        Action::Shape(Intent::ConfirmClear),
    ] {
        // Seed the displayed model for each variant while the session task is held.
        lock(&link.mailbox).weapon_proficiency = panel.clone();
        if matches!(action, Action::Shape(Intent::ConfirmClear)) {
            assert!(link.weapon_proficiency_action_bound(&panel, Action::Shape(Intent::Clear)));
        }
        assert!(link.weapon_proficiency_action_bound(&link.weapon_proficiency_panel(), action));
        let pending = link.weapon_proficiency_panel();
        assert!(pending.pending);
        assert!(link.weapon_proficiency_action_bound(&pending, Action::Close));
    }
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_projected_notice_retires_after_options_refused_logout() -> TestResult {
    check_projected_notice_after_options(false)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_projected_notice_retires_after_options_marker_failure() -> TestResult {
    check_projected_notice_after_options(true)
}

fn check_projected_notice_after_options(marker_failure: bool) -> TestResult {
    use crate::play::{PlayEvent, feature_0195_weapon_proficiency::protocol::receipt};

    // Forgetting retires the notices of the named character in the whole process, so the two
    // parallel tests must not share one.
    let characters = if marker_failure {
        ["projected-marker-remember", "projected-marker-stay"]
    } else {
        ["projected-options-remember", "projected-options-stay"]
    };
    for (remember, character) in [true, false].into_iter().zip(characters) {
        proficiency_recovery_thread(move || {
            let (link, commands, outbox) =
                crate::play::PlayLink::proficiency_notice_test_channel(character, !remember)?;
            let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                .ok_or("receipt fixture WorldId")?;
            let (wire, _sent) = tokio::sync::mpsc::unbounded_channel();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), async {
                        let task = tokio::spawn(run_session(
                            OptionsPeer {
                                peer: Peer {
                                    paid: Arc::default(),
                                    receipt: None,
                                },
                                handoff: false,
                                hold_map_marks: false,
                                probe: None,
                                interrupt_mutation: None,
                                wire,
                            },
                            commands,
                            outbox,
                        ));
                        while !link.weapon_proficiency_panel().selected {
                            tokio::task::yield_now().await;
                        }
                        link.test_proficiency_projected_options_forget(
                            remember,
                            marker_failure,
                            |apply| {
                                receipt::with_device_forget_fixture(
                                    (world, character.into()),
                                    apply,
                                );
                            },
                            async |link| {
                                loop {
                                    if let Some(PlayEvent::LogoutRefused(result)) = link.poll() {
                                        assert!(matches!(
                                            result,
                                            Some(LogoutResult::InFight { .. })
                                        ));
                                        return Ok(());
                                    }
                                    tokio::task::yield_now().await;
                                }
                            },
                        )
                        .await?;
                        task.await?;
                        Ok(())
                    })
                    .await?
                })
        })?;
    }
    Ok(())
}

#[tokio::test]
async fn proficiency_stale_submission_stamp_never_reaches_wire() -> TestResult {
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;

    let character = "stale-stamp-no-probe";
    let (_link, _commands, outbox) =
        crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
    let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
        .ok_or("receipt fixture WorldId")?;
    let stamp = receipt::submission_stamp();
    receipt::with_device_forget_fixture((world, character.into()), || {
        receipt::device_receipt_retirement()();
    });
    assert_ne!(stamp, receipt::submission_stamp());
    let queries = Arc::new(Mutex::new(Vec::new()));
    let mut peer = Peer {
        paid: Arc::default(),
        receipt: Some(ReceiptPeer {
            probes: None,
            session: 1,
            next_command_id: 31,
            response: None,
            selected: true,
            queries: queries.clone(),
            ready: None,
        }),
    };
    let result = receipt::exchange(
        &mut peer,
        &receipt::Admission::new(&outbox),
        &FeatureCommand {
            capability: 195,
            kind: 378,
            payload: vec![0, 0, 1, 2, 0, 0],
        },
        stamp,
    )
    .await;
    assert_eq!(
        peer.receipt.as_ref().ok_or("receipt peer")?.next_command_id,
        31
    );
    assert_eq!(result?.status, CommandStatus::Rejected);
    assert!(
        queries
            .lock()
            .map_err(|_| "receipt queries lock")?
            .is_empty()
    );
    Ok(())
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_forget_removes_recovery_logout() -> TestResult {
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;

    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                for remember in [false, true] {
                    for marker_failure in [false, true] {
                        for interrupted in [false, true] {
                            tokio::time::timeout(Duration::from_secs(5), async {
                                let character = format!(
                                    "forget-guidance-{remember}-{marker_failure}-{interrupted}"
                                );
                                retain_paid_submission(&character, WORLD_A).await?;
                                let world =
                                    oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                                        .ok_or("receipt fixture WorldId")?;
                                let (link, commands, outbox) =
                                    crate::play::PlayLink::admitted_play_channel(
                                        WORLD_A, &character,
                                    );
                                let (wire, _sent) = tokio::sync::mpsc::unbounded_channel();
                                let (ready, settled) = tokio::sync::oneshot::channel();
                                let task = tokio::spawn(run_session(
                                    OptionsPeer {
                                        peer: Peer {
                                            paid: Arc::default(),
                                            receipt: Some(ReceiptPeer {
                                                probes: None,
                                                session: 2,
                                                next_command_id: 31,
                                                response: Some(if interrupted {
                                                    LookupReply::Handoff
                                                } else {
                                                    LookupReply::Rejected
                                                }),
                                                selected: true,
                                                queries: Arc::default(),
                                                ready: Some(ready),
                                            }),
                                        },
                                        handoff: false,
                                        hold_map_marks: false,
                                        probe: None,
                                        interrupt_mutation: None,
                                        wire,
                                    },
                                    commands,
                                    outbox.clone(),
                                ));
                                settled.await?;
                                if interrupted {
                                    assert!(outbox.scope_waiting());
                                    link.scope_presented(receipt_session(9));
                                }
                                while outbox.scope_waiting()
                                    || !link.weapon_proficiency_panel().state_selected
                                {
                                    tokio::task::yield_now().await;
                                }
                                link.test_proficiency_forget_guidance(
                                    remember,
                                    marker_failure,
                                    |apply| {
                                        receipt::with_device_forget_fixture(
                                            (world, character),
                                            apply,
                                        );
                                    },
                                )
                                .await?;
                                task.await?;
                                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                            })
                            .await??;
                        }
                    }
                }
                Ok(())
            })
    })
}

type WireError = Box<dyn std::error::Error + Send + Sync>;

struct PausedWriter {
    stream: tokio::io::DuplexStream,
    frames_before_barrier: usize,
    started: Option<tokio::sync::oneshot::Sender<()>>,
    resume: Option<tokio::sync::oneshot::Receiver<()>>,
}

impl tokio::io::AsyncRead for PausedWriter {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_read(cx, buffer)
    }
}

impl tokio::io::AsyncWrite for PausedWriter {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        use std::{future::Future, pin::Pin, task::ready};
        if self.frames_before_barrier == 0 {
            if let Some(started) = self.started.take() {
                let _ = started.send(());
            }
            if let Some(resume) = &mut self.resume {
                ready!(Pin::new(resume).poll(cx)).map_err(std::io::Error::other)?;
                self.resume = None;
            }
        }
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::ready!(std::pin::Pin::new(&mut self.stream).poll_flush(cx))?;
        self.frames_before_barrier = self.frames_before_barrier.saturating_sub(1);
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

async fn shaping_wire_peer(
    mut peer: tokio::io::DuplexStream,
    caps: &[u32],
    operation: ModificationOperation,
) -> Result<Vec<ModificationRequest>, WireError> {
    use oteryn_client_runtime::weapon_proficiency_state::Slot;
    use oteryn_session::{read_frame, test_support::wire, write_frame};

    read_frame(&mut peer).await?;
    write_frame(
        &mut peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&receipt_session(1))?,
            world_id: wire::WorldId::decode(&receipt_session(2))?,
            channel_id: wire::ChannelId::decode(&receipt_session(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    use wire::{item_view, world_spatial_entities as spatial};
    let actor_position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own_identity = receipt_session(4);
    let actors =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position,
            own_identity,
            entities: vec![spatial::WorldSpatialEntity {
                entity: spatial::EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                kind: spatial::EntityKind::Player,
                position: actor_position,
                display_name: None,
                motion: None,
                detail: spatial::EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let inventory = item_view::encode_character_inventory(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let container = item_view::encode_open_container(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &actors,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: 9,
                revision: 0,
                snapshot_type: 1,
                payload: &inventory,
            },
            wire::DomainSnapshot {
                domain_id: 11,
                revision: 0,
                snapshot_type: 1,
                payload: &container,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    let mut state = State {
        definition: 258,
        revision: 123,
        slots: [
            (operation != ModificationOperation::Modify { level: 0 }).then(|| Slot {
                level: 0,
                rank: 1,
                current: "Attack +1".into(),
                next: "Attack +2".into(),
                maximum: "Attack +10".into(),
                offers: if matches!(operation, ModificationOperation::ReshapeChoose { .. }) {
                    vec!["Defence +2".into(), "Skill +2".into(), "Health +2".into()]
                } else {
                    Vec::new()
                },
            }),
            None,
        ],
        modify_dust: [250, 1000],
        rank_dust: [25; 10],
        reshape_dust: 100,
        clear_dust: 10,
        orbs: 1,
    }
    .encode()
    .ok_or("shaping state")?;
    if caps.contains(&736) {
        state.extend([42; 16]);
    }
    let catalogue = catalogue().encode().ok_or("catalogue")?;
    let mut seen_catalogue = false;
    let mut mutations = Vec::new();
    for sequence in 1.. {
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        let (status, payload) = match command.command_type {
            660 => (CommandStatus::Accepted, catalogue.as_slice()),
            732 => (CommandStatus::Accepted, state.as_slice()),
            kind => {
                mutations.push(
                    ModificationRequest::decode(kind, command.payload).ok_or("shaping mutation")?,
                );
                (CommandStatus::Rejected, &[][..])
            }
        };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, sequence, command.command_id, status, payload)?,
        )
        .await?;
        if command.command_type == 660 && std::mem::replace(&mut seen_catalogue, true) {
            break;
        }
    }
    Ok(mutations)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_forget_fences_mutation_frame_write() -> TestResult {
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
    use oteryn_session::{Admission, Session, test_support::wire};

    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut observed = Vec::new();
                for caps in [&[4, 6, 195, 448][..], &[4, 6, 195, 448, 736][..]] {
                    for operation in [
                        ModificationOperation::Modify { level: 0 },
                        ModificationOperation::RankUp,
                        ModificationOperation::OrbRank,
                        ModificationOperation::ReshapeOffer,
                        ModificationOperation::ReshapeChoose { choice: Some(2) },
                        ModificationOperation::ReshapeChoose { choice: None },
                        ModificationOperation::Clear,
                    ] {
                        tokio::time::timeout(Duration::from_secs(5), async {
                            let character = format!("forget-mutation-write-{caps:?}-{operation:?}");
                            let (link, commands, outbox) =
                                crate::play::PlayLink::admitted_play_channel(WORLD_A, &character);
                            let world =
                                oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                                    .ok_or("receipt fixture WorldId")?;
                            let (stream, peer) = tokio::io::duplex(8192);
                            let (started, writing) = tokio::sync::oneshot::channel();
                            let (release, resume) = tokio::sync::oneshot::channel();
                            let server = tokio::spawn(shaping_wire_peer(peer, caps, operation));
                            let session = Session::admit(
                                PausedWriter {
                                    stream,
                                    // Bootstrap, catalogue, shaping selection, and the 736 placement probe.
                                    frames_before_barrier: 3 + usize::from(caps.contains(&736)),
                                    started: Some(started),
                                    resume: Some(resume),
                                },
                                Admission {
                                    appearance_items: None,
                                    schema_revision: 1,
                                    character_id: wire::CharacterId::decode(&receipt_session(4))?,
                                    admission_material: b"forget-mutation",
                                    client_build_id: "forget-mutation",
                                    supported_capabilities: caps,
                                    deadline: Duration::from_secs(5),
                                },
                            )
                            .await;
                            let session = match session {
                                Ok(session) => session,
                                Err(error) => {
                                    return Err(format!(
                                        "admission: {error:?}, peer: {:?}",
                                        server.await
                                    )
                                    .into());
                                }
                            };
                            let task = tokio::spawn(run_session(session, commands, outbox));
                            while !link.weapon_proficiency_panel().state_selected {
                                tokio::task::yield_now().await;
                            }
                            link.test_proficiency_forget_while_writing(
                                operation,
                                writing,
                                release,
                                |apply| {
                                    receipt::with_device_forget_fixture((world, character), apply);
                                },
                            )
                            .await?;
                            let sent = server.await??;
                            if !sent.is_empty() {
                                observed.push((caps, operation, sent));
                            }
                            task.await?;
                            Ok::<_, WireError>(())
                        })
                        .await??;
                    }
                }
                assert!(
                    observed.is_empty(),
                    "old mutations reached the transport: {observed:?}"
                );
                Ok(())
            })
    })
}
