//! NBREL3: a refused guard consumes only its reserved command, never the session.
use super::*;
use crate::durability::DurabilityError;
use crate::gameplay_transport::world_spatial::decode_step_result;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatSpeechMode,
    decode_chat_intent_result, encode_chat_intent,
};

struct GuardAuthority {
    movement: StepAuthority,
    failure: Cell<Option<fn() -> DurabilityError>>,
    activity: bool,
    retry: bool,
    training_calls: Cell<usize>,
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
}

impl GuardAuthority {
    async fn guard(&self, admitted: AdmittedSession) -> Result<(), DurabilityError> {
        let attempt = || self.failure.take().map_or(Ok(()), |failure| Err(failure()));
        if self.retry {
            crate::gameplay_transport::AdmissionRetryBudget::new(&admitted.game_session_id)
                .retry_command_guard(async || attempt())
                .await
        } else {
            attempt()
        }
    }
}

impl FreshAdmissionAuthority for GuardAuthority {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn house_transfer_input(&self, admitted: AdmittedSession) -> Result<(), DurabilityError> {
        if self.activity {
            Ok(())
        } else {
            self.guard(admitted).await
        }
    }

    async fn activity_transfer_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), DurabilityError> {
        if self.activity {
            self.guard(admitted).await
        } else {
            Ok(())
        }
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        Some(Default::default())
    }

    async fn cyclopedia_tracker_snapshot(&self, _: AdmittedSession) -> Option<Vec<u8>> {
        use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerSnapshot, encode_domain_snapshot};
        encode_domain_snapshot(
            &TrackerSnapshot {
                boss: false,
                entries: Vec::new(),
            },
            &TrackerSnapshot {
                boss: true,
                entries: Vec::new(),
            },
        )
    }

    async fn player_trade_open(&self, _: AdmittedSession) -> Option<()> {
        Some(())
    }

    async fn player_trade_observation(
        &self,
        _: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)> {
        Some((1, Default::default(), false))
    }

    async fn training_activity(&self, _: AdmittedSession, _: u32) -> bool {
        self.training_calls.set(self.training_calls.get() + 1);
        true
    }

    async fn paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> (StepOutcome, Option<std::time::Duration>) {
        self.movement.paced_step(actor, session, direction).await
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

    async fn observe_expert_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes> {
        use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
        Some(ExpertFightModes {
            modes: FightModes::DEFAULT,
            expert: ExpertMode::Dove,
        })
    }

    async fn charm_progression_command(
        &self,
        _: AdmittedSession,
        _: u64,
        _: u32,
        payload: &[u8],
    ) -> crate::gameplay_transport::guild_intent::GuildReply {
        assert_eq!(
            oteryn_protocol_oteryn::charm_progression::decode_charm_progression_request(payload),
            Ok(oteryn_protocol_oteryn::charm_progression::CharmProgressionAction::Query),
        );
        crate::gameplay_transport::guild_intent::GuildReply::Payload(vec![1])
    }

    async fn attack_target(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        _: Option<WireEntityRef>,
    ) -> AttackIntentDisposition {
        AttackIntentDisposition::Ok
    }

    async fn cyclopedia_character_command(
        &self,
        _: AdmittedSession,
        _: u64,
        _: u32,
        payload: &[u8],
    ) -> Result<Vec<u8>, ()> {
        use oteryn_protocol_oteryn::cyclopedia_character::{CharacterTab, GeneralStats, TabView};
        assert_eq!(payload, [CharacterTab::GeneralStats as u8]);
        TabView::GeneralStats(GeneralStats::default())
            .encode()
            .map_err(|_| ())
    }

    async fn logout(&self, _: AdmittedSession) -> LogoutReply {
        LogoutReply::Result(LogoutResult::Accepted)
    }

    async fn chat_intent_completion(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        _: ChatIntent,
    ) -> Option<(ChatIntentResult, Option<SpellCastOutcome>)> {
        // An owner call would leave the command pending instead of terminalizing it.
        None
    }
}

fn guard_case(
    failure: fn() -> DurabilityError,
    transient: bool,
    command_type: u32,
    capabilities: &'static [u32],
    house: bool,
) -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async {
                let refused = if command_type == COMMAND_TYPE_CHAT_INTENT {
                    let payload = encode_chat_intent(&ChatIntent::Say {
                        mode: ChatSpeechMode::Say,
                        text: "hello".into(),
                    })
                    .map_err(|error| format!("{error:?}"))?;
                    oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue {
                            command_id: 1,
                            command_type,
                            payload: &payload,
                        },
                    )?
                } else if command_type == oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT {
                    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode, encode_expert_fight_modes};
                    let payload = encode_expert_fight_modes(&ExpertFightModes {
                        modes: FightModes::DEFAULT,
                        expert: ExpertMode::Dove,
                    });
                    oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue { command_id: 1, command_type, payload: &payload },
                    )?
                } else if command_type == oteryn_protocol_oteryn::arena::COMMAND_TYPE_ARENA_MATCH {
                    use oteryn_protocol_oteryn::arena::{ArenaAction, encode_match_request};
                    let payload = encode_match_request(ArenaAction::Enter)
                        .map_err(|error| format!("{error:?}"))?;
                    oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue { command_id: 1, command_type, payload: &payload },
                    )?
                } else if command_type == oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY {
                    use oteryn_protocol_oteryn::prey::{Request, encode_request};
                    let payload = encode_request(&Request::Query).map_err(|error| format!("{error:?}"))?;
                    oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue { command_id: 1, command_type, payload: &payload },
                    )?
                } else {
                    command(1, 1, u64::from(command_type), StepDirection::East)
                };
                let mut admitted = positioned()?;
                admitted.continuity.house_input_pending = Some(true);
                let expert = command_type
                    == oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT;
                let offered = crate::gameplay_transport::prey::offered(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    command_type == oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY,
                );
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(&offered, capabilities).ok_or("capability selection")?;
                if expert {
                    assert!(admitted.continuity.selected_capabilities.command_selected(command_type));
                }
                if house {
                    place_in_house(&mut admitted)?;
                }
                let step = u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
                for activity in [false, true] {
                    let authority = GuardAuthority {
                        movement: StepAuthority {
                            steps: RefCell::new(Vec::new()),
                            tutorial_notices: Default::default(),
                        },
                        failure: Cell::new(Some(failure)),
                        activity,
                        retry: false,
                        training_calls: Cell::new(0),
                        commands: Default::default(),
                    };
                    let (end, frames) = drive_session(
                        &authority,
                        admitted,
                        &[
                            refused.clone(),
                            refused.clone(),
                            command(1, 2, step, StepDirection::North),
                        ],
                    )
                    .await?;
                    assert!(
                        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                        "{end:?}"
                    );
                    let results: Vec<_> = frames
                        .iter()
                        .map(|frame| decode_wire_envelope(frame))
                        .collect::<Result<Vec<_>, _>>()?
                        .into_iter()
                        .filter(|envelope| envelope.message_type() == MessageType::CommandResult)
                        .map(|envelope| {
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if transient {
                        assert_eq!(
                            results.len(),
                            3,
                            "busy guard must keep the command stream open"
                        );
                        assert_eq!(results[0].command_id, 1);
                        if command_type == oteryn_protocol_oteryn::arena::COMMAND_TYPE_ARENA_MATCH {
                            assert_eq!(
                                results[0].status, CommandStatus::Accepted,
                                "Arena guard must send its typed Busy result, payload={:?}",
                                results[0].payload,
                            );
                        } else {
                            assert_eq!(results[0].status, CommandStatus::Rejected);
                        }
                        match command_type {
                            oteryn_protocol_oteryn::arena::COMMAND_TYPE_ARENA_MATCH => {
                                use oteryn_protocol_oteryn::arena::{ArenaDisposition, decode_match_result};
                                assert_eq!(
                                    decode_match_result(results[0].payload).map(|result| result.disposition),
                                    Ok(ArenaDisposition::Busy),
                                );
                            }
                            kind if matches!(failure(), DurabilityError::RootUnavailable)
                                && admitted.continuity.selected_capabilities.command_selected(kind)
                                && matches!(
                                    kind,
                                    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                                        | COMMAND_TYPE_CHAT_INTENT
                                        | oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT
                                ) =>
                            {
                                assert_eq!(results[0].payload, oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL);
                            }
                            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                                assert_eq!(
                                    decode_step_result(results[0].payload),
                                    Ok(StepDisposition::Rejected)
                                );
                                assert_eq!(
                                    results[0].payload,
                                    &[0x08, 0x03],
                                    "STEP refusal receipt in House={house}"
                                );
                            }
                            COMMAND_TYPE_CHAT_INTENT
                                if capabilities.contains(&CAPABILITY_CHAT_V1) =>
                            {
                                assert_eq!(
                                    decode_chat_intent_result(results[0].payload),
                                    Ok(ChatIntentResult {
                                        disposition: ChatDisposition::ChatUnavailable,
                                        wait_seconds: 0,
                                    })
                                );
                            }
                            oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => {
                                assert_eq!(
                                    results[0].payload,
                                    oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
                                );
                            }
                            oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY => {
                                assert_eq!(results[0].payload, oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL);
                            }
                            _ => assert!(results[0].payload.is_empty()),
                        }
                        assert_eq!(results[1].command_id, 1);
                        assert_eq!(results[1].status, CommandStatus::DuplicateReplay);
                        assert_eq!(results[1].payload, results[0].payload);
                        assert_eq!(results[2].command_id, 2);
                        assert_eq!(results[2].status, CommandStatus::Accepted);
                        assert_eq!(
                            decode_step_result(results[2].payload),
                            Ok(StepDisposition::Blocked)
                        );
                        assert_eq!(*authority.movement.steps.borrow(), [StepDirection::North]);
                    } else {
                        assert!(
                            results.is_empty(),
                            "fence mismatch must disconnect before a result"
                        );
                        assert!(authority.movement.steps.borrow().is_empty());
                    }
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "guard test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn house_transfer_guard_deadline_defers_and_replay_never_executes() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootPassDeadlineExceeded,
        true,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        false,
    )
}

#[test]
fn house_transfer_guard_unavailable_defers_and_replay_never_executes() -> Result<(), Box<dyn Error>>
{
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        false,
    )
}

#[test]
fn house_transfer_guard_fence_mismatch_disconnects() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::Unavailable,
        false,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        false,
    )
}

#[test]
fn selected_chat_guard_deferral_returns_typed_rejection() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_CHAT_INTENT,
        &[CAPABILITY_CHAT_V1],
        false,
    )?;
    guard_case(
        || DurabilityError::RootPassDeadlineExceeded,
        true,
        COMMAND_TYPE_CHAT_INTENT,
        &[CAPABILITY_CHAT_V1],
        false,
    )
}

#[test]
fn unselected_chat_and_unknown_command_keep_empty_guard_rejection() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_CHAT_INTENT,
        &[],
        false,
    )?;
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        999,
        &[CAPABILITY_CHAT_V1],
        false,
    )
}

#[test]
fn house_scope_step_guard_defers_and_replay_never_executes() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootPassDeadlineExceeded,
        true,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        true,
    )?;
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        true,
    )
}

#[test]
fn ordinary_commands_ignore_busy_house_input_holder() -> Result<(), Box<dyn Error>> {
    ordinary_commands_with_house_flag(Some(false))
}

#[test]
fn non_house_command_does_not_wait_on_house_transfer_guard() -> Result<(), Box<dyn Error>> {
    ordinary_commands_with_house_flag(SessionContinuity::FRESH.house_input_pending)
}

fn ordinary_commands_with_house_flag(pending: Option<bool>) -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{
        ClientCommandValue, attack, cyclopedia_character as cyclopedia,
        house_transfer::CAPABILITY_HOUSE_TRANSFER_V1, logout, world_spatial::encode_step_intent,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async {
                let mut admitted = positioned()?;
                let caps = [
                    CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    attack::CAPABILITY_ATTACK_V1,
                    logout::CAPABILITY_LOGOUT_V1,
                    CAPABILITY_HOUSE_TRANSFER_V1,
                    cyclopedia::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                ];
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &caps,
                )
                .ok_or("capability selection")?;
                assert_eq!(admitted.continuity.selected_capabilities.as_slice(), caps);
                admitted.continuity.house_input_pending = pending;
                let authority = GuardAuthority {
                    movement: StepAuthority {
                        steps: RefCell::new(Vec::new()),
                        tutorial_notices: Default::default(),
                    },
                    failure: Cell::new(Some(|| DurabilityError::RootUnavailable)),
                    activity: false,
                    retry: false,
                    training_calls: Cell::new(0),
                    commands: Default::default(),
                };
                let commands = [
                    (
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                        encode_step_intent(StepDirection::East),
                    ),
                    (
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                        attack::encode_attack_target_intent(None).map_err(|e| format!("{e:?}"))?,
                    ),
                    (
                        cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                        vec![cyclopedia::CharacterTab::GeneralStats as u8],
                    ),
                    (
                        logout::COMMAND_TYPE_LOGOUT_INTENT,
                        logout::encode_logout_intent(),
                    ),
                ];
                let frames = commands
                    .iter()
                    .zip(1..)
                    .map(|((command_type, payload), command_id)| {
                        oteryn_protocol_oteryn::encode_client_command(
                            admitted.continuity.connection_generation,
                            &ClientCommandValue {
                                command_id,
                                command_type: *command_type,
                                payload,
                            },
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let (_, replies) = drive_session(&authority, admitted, &frames).await?;
                let mut results = Vec::new();
                for reply in &replies {
                    let envelope = decode_wire_envelope(reply)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let result =
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                        results.push((result.command_id, result.status));
                    }
                }
                assert_eq!(
                    results,
                    [
                        (1, CommandStatus::Accepted),
                        (2, CommandStatus::Accepted),
                        (3, CommandStatus::Accepted),
                        (4, CommandStatus::Accepted),
                    ]
                );
                assert_eq!(*authority.movement.steps.borrow(), [StepDirection::East]);
                assert!(authority.failure.get().is_some(), "busy guard was called");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "guard test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn selected_expert_mode_guard_deferral_returns_retryable_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{attack::CAPABILITY_ATTACK_V1, pvp_expert::*};
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ATTACK_V1,
            CAPABILITY_PVP_EXPERT_V1,
        ],
        false,
    )?;
    guard_case(
        || DurabilityError::RootPassDeadlineExceeded,
        true,
        COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ATTACK_V1,
            CAPABILITY_PVP_EXPERT_V1,
        ],
        false,
    )
}

#[test]
fn accepted_charm_query_logs_the_recovered_guard_failure() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::charm_progression as wire;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            for (activity, stage, error, failure) in [
                (
                    false,
                    "house_transfer_input",
                    "RootUnavailable",
                    (|| DurabilityError::RootUnavailable) as fn() -> DurabilityError,
                ),
                (
                    true,
                    "activity_transfer_input",
                    "RootPassDeadlineExceeded",
                    || DurabilityError::RootPassDeadlineExceeded,
                ),
            ] {
                let mut result = Ok(());
                let lines = oteryn_error_codes::capture(|| {
                    result = run(super::super::with_connection_trace([0x53; 16], async {
                        let mut admitted = positioned()?;
                        let capability = wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1;
                        let offered =
                            crate::gameplay_transport::charm_progression::offered(&[], true);
                        admitted.continuity.selected_capabilities =
                            SelectedCapabilities::select(&offered, &[capability])
                                .ok_or("Charm capability")?;
                        let authority = GuardAuthority {
                            movement: StepAuthority {
                                steps: RefCell::new(Vec::new()),
                                tutorial_notices: Default::default(),
                            },
                            failure: Cell::new(Some(failure)),
                            activity,
                            retry: true,
                            commands: Default::default(),
                        };
                        let payload = wire::encode_charm_progression_request(
                            &wire::CharmProgressionAction::Query,
                        )
                        .map_err(|error| format!("{error:?}"))?;
                        let frame = oteryn_protocol_oteryn::encode_client_command(
                            admitted.continuity.connection_generation,
                            &oteryn_protocol_oteryn::ClientCommandValue {
                                command_id: 1,
                                command_type: wire::COMMAND_TYPE_CHARM_PROGRESSION,
                                payload: &payload,
                            },
                        )?;
                        let (_, frames) = drive_session(&authority, admitted, &[frame]).await?;
                        let mut receipts = Vec::new();
                        for frame in &frames {
                            let envelope = decode_wire_envelope(frame)?;
                            if envelope.message_type() == MessageType::CommandResult {
                                let result = oteryn_protocol_oteryn::decode_command_result(
                                    envelope.payload(),
                                )?;
                                receipts.push((result.command_id, result.status));
                            }
                        }
                        assert_eq!(receipts, [(1, CommandStatus::Accepted)]);
                        Ok(())
                    }));
                });
                result.map_err(|error| error.to_string())?;
                let recovered: Vec<_> = lines
                    .iter()
                    .filter(|line| line.contains("event=charm_guard_recovered "))
                    .collect();
                assert_eq!(recovered.len(), 1, "{lines:?}");
                let line = recovered[0];
                assert!(line.contains("session=53535353-5353-5353-5353-535353535353"));
                assert!(line.contains(&format!("stage={stage}")));
                assert!(line.contains(&format!("error={error}")));
                assert!(line.contains("attempts=2"));
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "Charm guard scenario thread panicked")?
        .map_err(Into::into)
}

#[test]
fn close_site_logs_underlying_error() -> Result<(), Box<dyn Error>> {
    assert_invalid_guard_close(false)
}

#[test]
fn serve_close_logs_originating_error_kind() -> Result<(), Box<dyn Error>> {
    assert_invalid_guard_close(true)
}

fn assert_invalid_guard_close(structured: bool) -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut outcome = Ok(());
            let logs = oteryn_error_codes::capture(|| {
                outcome = run(async {
                    let admitted = positioned()?;
                    let owner = GuardAuthority {
                        movement: StepAuthority {
                            steps: RefCell::new(Vec::new()),
                            tutorial_notices: Default::default(),
                        },
                        failure: Cell::new(Some(|| DurabilityError::InvalidStoredState)),
                        activity: true,
                        retry: false,
                        commands: Default::default(),
                    };
                    let (end, frames) = drive_session(
                        &owner,
                        admitted,
                        &[command(
                            1,
                            1,
                            u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                            StepDirection::East,
                        )],
                    )
                    .await?;
                    assert!(
                        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                        "{end:?}"
                    );
                    for frame in &frames {
                        assert_ne!(
                            decode_wire_envelope(frame)?.message_type(),
                            MessageType::CommandResult
                        );
                    }
                    assert!(owner.failure.get().is_none());
                    Ok(())
                });
            });
            outcome.map_err(|error| error.to_string())?;
            if structured {
                let close: Vec<_> = logs
                    .iter()
                    .filter(|line| line.contains("event=serve_command_close"))
                    .collect();
                assert_eq!(close.len(), 1, "{logs:#?}");
                let step = COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
                for field in [
                    "stage=activity_transfer_input",
                    "kind=InvalidStoredState",
                    "next_command_id=2",
                    &format!("command={step}"),
                ] {
                    assert!(close[0].contains(field), "missing {field}: {close:?}");
                }
                return Ok(());
            }
            assert!(
                logs.iter()
                    .any(|line| line.contains("event=serve_command_end")
                        && line.contains("command_id=1")
                        && line.contains("source=activity_transfer_input")
                        && line.contains("error=InvalidStoredState")),
                "{logs:#?}"
            );
            Ok::<(), String>(())
        })?
        .join()
        .map_err(|_| "command close log test panicked")??;
    Ok(())
}

#[test]
fn guard_deferral_returns_typed_retryable_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::arena::{CAPABILITY_ARENA_V1, COMMAND_TYPE_ARENA_MATCH};
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_ARENA_MATCH,
        &[CAPABILITY_ARENA_V1],
        false,
    )
}

#[test]
fn prey_query_deferral_returns_typed_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::prey::{CAPABILITY_PREY_V1, COMMAND_TYPE_PREY};
    guard_case(
        || DurabilityError::RootUnavailable,
        true,
        COMMAND_TYPE_PREY,
        &[CAPABILITY_PREY_V1],
        false,
    )
}

fn place_in_house(admitted: &mut AdmittedSession) -> Result<(), Box<dyn Error>> {
    use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
    admitted.item_fence = Some(CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(CHARACTER)
            .map_err(|error| format!("{error:?}"))?,
        game_session_id: admitted.game_session_id,
        connection_generation: ConnectionGeneration::new(1)
            .map_err(|error| format!("{error:?}"))?,
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::instance(admitted.world_id, uuid_v7(0x66))
            .map_err(|error| format!("{error:?}"))?,
        scope_ownership_generation: ScopeOwnershipGeneration::new(1)
            .map_err(|error| format!("{error:?}"))?,
    });
    Ok(())
}

#[test]
fn every_registered_command_gets_busy_refusal_from_both_guards() -> Result<(), Box<dyn Error>> {
    use crate::gameplay_transport::capabilities::OfferedCapability;
    use oteryn_protocol_oteryn::{
        COMMAND_BUSY_REFUSAL, ClientCommandValue, capability_tables::GATED, encode_client_command,
        house_transfer::COMMAND_TYPE_HOUSE_TRANSFER, world_spatial::encode_step_intent,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let command_types = [COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, COMMAND_TYPE_HOUSE_TRANSFER]
                    .into_iter()
                    .chain(super::super::serve::REGISTERED_ROUTES.iter().map(|&(kind, _)| kind));
                for command_type in command_types {
                    // Select the owners of this command without enabling unrelated snapshot domains.
                    let supported: Vec<_> = GATED.iter()
                        .filter(|(_, commands, _)| commands.contains(&command_type))
                        .map(|&(id, _, _)| id)
                        .collect();
                    let offered: Vec<_> = supported.iter()
                        .map(|&id| OfferedCapability { id, requires: &[] })
                        .collect();
                    let mut admitted = positioned()?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(&offered, &supported).ok_or("capability selection")?;
                    assert!(admitted.continuity.selected_capabilities.command_selected(command_type));
                    let step = encode_step_intent(StepDirection::East);
                    let bytes = encode_client_command(1, &ClientCommandValue {
                        command_id: 1,
                        command_type,
                        payload: if command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT { &step } else { &[] },
                    })?;
                    for house in [false, true] {
                        if house {
                            place_in_house(&mut admitted)?;
                        }
                        for activity in [false, true] {
                            let authority = GuardAuthority {
                                movement: StepAuthority {
                                    steps: RefCell::new(Vec::new()),
                                    tutorial_notices: Default::default(),
                                },
                                failure: Cell::new(Some(|| DurabilityError::RootUnavailable)),
                                activity,
                                training_calls: Cell::new(0),
                                commands: Default::default(),
                            };
                            let (_, frames) = drive_session(&authority, admitted, std::slice::from_ref(&bytes)).await?;
                            let mut results = Vec::new();
                            for frame in &frames {
                                let envelope = decode_wire_envelope(frame)?;
                                if envelope.message_type() == MessageType::CommandResult {
                                    let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                                    results.push((result.command_id, result.status, result.payload));
                                }
                            }
                            assert!(authority.failure.get().is_none(), "guard not reached for {command_type}, House={house}, activity guard={activity}");
                            assert_eq!(authority.training_calls.get(), 0);
                            assert!(authority.movement.steps.borrow().is_empty());
                            assert_eq!(
                                results,
                                [(1, CommandStatus::Rejected, COMMAND_BUSY_REFUSAL)],
                                "command {command_type}, House={house}, activity guard={activity}",
                            );
                        }
                    }
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "guard table test thread panicked")?
        .map_err(Into::into)
}
