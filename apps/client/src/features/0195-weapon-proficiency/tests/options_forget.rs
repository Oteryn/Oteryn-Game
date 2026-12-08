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
        assert!(!self.handoff, "handoff must discard the queued logout");
        Ok(Some(LogoutResult::InFight {
            retry_after_ms: 2_001,
        }))
    }
}

impl crate::play::Outbox {
    pub(crate) fn test_proficiency_options_surviving_admission(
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

#[test]
fn proficiency_projected_notice_retires_after_options_refused_logout() -> TestResult {
    check_projected_notice_after_options(false)
}

#[test]
fn proficiency_projected_notice_retires_after_options_marker_failure() -> TestResult {
    check_projected_notice_after_options(true)
}

fn check_projected_notice_after_options(marker_failure: bool) -> TestResult {
    use crate::play::{PlayEvent, feature_0195_weapon_proficiency::protocol::receipt};

    for (remember, character) in [
        (true, "projected-options-remember"),
        (false, "projected-options-stay"),
    ] {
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
