use super::*;

struct OptionsPeer {
    peer: Peer,
    handoff: bool,
    probe: Option<(
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
    wire: tokio::sync::mpsc::UnboundedSender<FeatureCommand>,
}

impl Stepper for OptionsPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        self.peer.feature_selected(capability)
    }
    fn game_session_id(&self) -> Option<[u8; 16]> {
        self.peer.game_session_id()
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        if let (448, 732) = (command.capability, command.kind)
            && let Some((started, resume)) = self.probe.take()
        {
            let result = self.peer.feature(command).await?;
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
        if command.capability == 195 {
            self.wire
                .send(command.clone())
                .map_err(|_| SessionError::SessionUnusable)?;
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
        forget: impl FnOnce(crate::play::PlayLink) -> TestResult<crate::play::PlayLink> + Send + 'static,
    ) -> TestResult {
        use crate::combat_input::PlayCommand;
        use crate::play::{PlayEvent, feature_0195_weapon_proficiency::protocol::receipt};
        use std::num::NonZeroU32;

        proficiency_recovery_thread(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async move {
                    tokio::time::timeout(Duration::from_secs(5), async move {
                        let character = if remember {
                            "refused-options-logout"
                        } else {
                            "handoff-options-logout"
                        };
                        let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                            .ok_or("receipt fixture WorldId")?;
                        let (link, commands, outbox) =
                            crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                        link.house_world(WORLD_A);
                        let (started, probing) = tokio::sync::oneshot::channel();
                        let (release, resume) = tokio::sync::oneshot::channel();
                        let (wire, mut sent) = tokio::sync::mpsc::unbounded_channel();
                        let task = tokio::spawn(run_session(
                            OptionsPeer {
                                peer: Peer {
                                    paid: Arc::default(),
                                    receipt: Some(ReceiptPeer {
                                        session: 1,
                                        next_command_id: 31,
                                        response: None,
                                        selected: true,
                                        queries: Arc::default(),
                                        ready: None,
                                    }),
                                },
                                handoff: !remember,
                                probe: Some((started, resume)),
                                wire,
                            },
                            commands,
                            outbox.clone(),
                        ));
                        let select = FeatureCommand {
                            capability: 195,
                            kind: 378,
                            payload: vec![0, 0, 1, 2, 0, 1],
                        };
                        let old = FeatureCommand {
                            payload: vec![0, 0, 1, 2, 0, 0],
                            ..select.clone()
                        };
                        link.commands
                            .send(PlayCommand::Feature(old))
                            .map_err(|_| "queue old select")?;
                        probing.await?;
                        let link =
                            receipt::with_device_forget_fixture((world, character.into()), || {
                                forget(link)
                            })?;
                        assert!(link.logout_pending(), "Options must queue logout");
                        release.send(()).map_err(|_| "release placement probe")?;
                        if remember {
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

                        let definition = NonZeroU32::new(258).ok_or("weapon definition")?;
                        let shaping = [
                            ModificationOperation::Modify { level: 0 },
                            ModificationOperation::RankUp,
                            ModificationOperation::OrbRank,
                            ModificationOperation::ReshapeOffer,
                            ModificationOperation::ReshapeChoose { choice: Some(0) },
                            ModificationOperation::Clear,
                        ]
                        .map(|operation| FeatureCommand {
                            capability: 195,
                            kind: operation.command_type(),
                            payload: ModificationRequest {
                                definition,
                                slot: 1,
                                operation,
                                expected_revision: 123,
                            }
                            .encode(),
                        });
                        let fresh: Vec<_> = std::iter::once(select).chain(shaping).collect();
                        let marker = FeatureCommand {
                            capability: 195,
                            kind: 660,
                            payload: vec![0; 4],
                        };
                        for command in fresh.iter().chain(std::iter::once(&marker)) {
                            link.commands
                                .send(PlayCommand::Feature(command.clone()))
                                .map_err(|_| "queue fresh command")?;
                        }
                        let mut mutations = Vec::new();
                        loop {
                            let command =
                                sent.recv().await.ok_or("wire closed before catalogue")?;
                            if command == marker {
                                break;
                            }
                            mutations.push(command);
                        }
                        assert_eq!(mutations, fresh, "only fresh mutations must reach the wire");
                        drop(link);
                        task.await?;
                        let (lookups, _) = proficiency_readmit(
                            character,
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
