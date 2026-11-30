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
                } else {
                    command(1, 1, u64::from(command_type), StepDirection::East)
                };
                let mut admitted = positioned()?;
                let expert = command_type
                    == oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT;
                let offered = if expert {
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
                } else {
                    crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES
                };
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(offered, capabilities).ok_or("capability selection")?;
                if expert {
                    assert!(admitted.continuity.selected_capabilities.command_selected(command_type));
                }
                if house {
                    use crate::foundation::{
                        ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
                    };
                    admitted.item_fence = Some(CurrentCharacterItemFence {
                        character_id: crate::domain::CharacterId::from_bytes(CHARACTER)
                            .map_err(|error| format!("{error:?}"))?,
                        game_session_id: admitted.game_session_id,
                        connection_generation: ConnectionGeneration::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                        character_lease_generation: 1,
                        runtime_scope: RuntimeScopeRefV1::instance(
                            admitted.world_id,
                            uuid_v7(0x66),
                        )
                        .map_err(|error| format!("{error:?}"))?,
                        scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                    });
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
                        assert_eq!(results[0].status, CommandStatus::Rejected);
                        match command_type {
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
                                        disposition: ChatDisposition::Rejected,
                                        wait_seconds: 0,
                                    })
                                );
                            }
                            oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => {
                                assert_eq!(results[0].payload, &[0x08, 0x06]);
                                assert_eq!(
                                    oteryn_protocol_oteryn::attack::decode_attack_intent_result(results[0].payload),
                                    Ok(oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected)
                                );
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
    )
}

#[test]
fn deferred_exercise_stop_returns_typed_wire_refusals() -> Result<(), Box<dyn Error>> {
    use crate::gameplay_transport::{
        capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES, item_view::ViewItem,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, actor_spell, container_tree, hotkey_equip, item_view, world_object,
    };
    use std::num::NonZeroU32;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                struct BusyExercise(Cell<usize>);
                impl FreshAdmissionAuthority for BusyExercise {
                    async fn admit(
                        &self,
                        _: FreshAdmissionAttempt<'_>,
                    ) -> Result<AdmittedSession, AdmissionRefusal> {
                        Err(AdmissionRefusal::Rejected)
                    }

                    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
                        Some(at(0))
                    }

                    async fn observe_character_inventory(
                        &self,
                        _: ExactActorRef,
                        _: GameSessionId,
                    ) -> Option<InventoryItems> {
                        Some(InventoryItems::default())
                    }

                    async fn observe_character_equipment(
                        &self,
                        _: ExactActorRef,
                        _: GameSessionId,
                    ) -> Option<Vec<(item_view::EquipmentSlot, ViewItem)>> {
                        Some(Vec::new())
                    }

                    async fn training_activity(&self, _: AdmittedSession, _: u32) -> Option<bool> {
                        self.0.set(self.0.get() + 1);
                        Some(false)
                    }
                }

                let mut admitted = positioned()?;
                let capabilities = [
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
                    container_tree::CAPABILITY_CONTAINER_TREE_V1,
                    item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
                    hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
                    actor_spell::CAPABILITY_SPELL_AIM_MODE_V1,
                ];
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &capabilities)
                        .ok_or("capabilities")?;
                assert_eq!(
                    admitted.continuity.selected_capabilities.as_slice(),
                    capabilities
                );
                let spell = actor_spell::SpellCastIntent {
                    spell: NonZeroU32::MIN,
                    target: actor_spell::SpellTarget::None,
                    aim_at_target: false,
                };
                let item_move = item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
                    source: item_view::ItemHandle::MIN,
                    destination: item_view::ItemMoveDestination::MainBackpack,
                })
                .map_err(|error| format!("move intent: {error:?}"))?;
                let mut counted_move = item_move.clone();
                counted_move.extend([0x30, 2]); // Command 9 count field.
                let use_intent = world_object::COMMAND_TYPE_USE_INTENT;
                let cast_intent = actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;
                let move_intent = item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
                let equip_intent = hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;
                let commands = [
                    (
                        use_intent,
                        world_object::encode_use_item_intent(item_view::ItemHandle::MIN),
                    ),
                    (cast_intent, actor_spell::encode_spell_cast_intent(&spell)),
                    (
                        cast_intent,
                        actor_spell::encode_aimed_spell_cast_intent(
                            &actor_spell::AimedSpellCastIntent {
                                intent: spell,
                                aim_mode: Some(actor_spell::SpellAimMode::Facing),
                            },
                        )
                        .map_err(|error| format!("aimed intent: {error:?}"))?,
                    ),
                    (move_intent, item_move),
                    (move_intent, counted_move),
                    (
                        equip_intent,
                        hotkey_equip::Request {
                            definition: NonZeroU32::MIN,
                        }
                        .encode()
                        .to_vec(),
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
                let authority = BusyExercise(Cell::new(0));
                let (_, replies) = drive_session(&authority, admitted, &frames).await?;
                assert_eq!(authority.0.get(), commands.len());
                let results = replies
                    .iter()
                    .map(|frame| decode_wire_envelope(frame))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .filter(|envelope| envelope.message_type() == MessageType::CommandResult)
                    .map(|envelope| {
                        oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let use_reply =
                    encode_use_result(UseDisposition::Rejected).map_err(|_| "Use result")?;
                let cast_reply = encode_spell_cast_result(SpellCastDisposition::Rejected);
                let move_reply =
                    item_view::encode_item_move_result(item_view::ItemMoveOutcome::Rejected)
                        .map_err(|error| format!("move result: {error:?}"))?;
                let expected = [
                    (CommandStatus::Rejected, &use_reply),
                    (CommandStatus::Rejected, &cast_reply),
                    (CommandStatus::Rejected, &cast_reply),
                    (CommandStatus::Accepted, &move_reply),
                    (CommandStatus::Accepted, &move_reply),
                    (CommandStatus::Accepted, &move_reply),
                ];
                assert_eq!(results.len(), expected.len());
                for ((result, (status, payload)), command_id) in
                    results.iter().zip(expected).zip(1..)
                {
                    assert_eq!(
                        (result.command_id, result.status, result.payload),
                        (command_id, status, payload.as_slice())
                    );
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "exercise deferral test thread panicked")?
        .map_err(Into::into)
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
    use oteryn_protocol_oteryn::{
        ClientCommandValue, attack, cyclopedia_character as cyclopedia,
        house_transfer::CAPABILITY_HOUSE_TRANSFER_V1, logout, world_spatial::encode_step_intent,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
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
                admitted.continuity.house_input_pending = Some(false);
                let authority = GuardAuthority {
                    movement: StepAuthority {
                        steps: RefCell::new(Vec::new()),
                        tutorial_notices: Default::default(),
                    },
                    failure: Cell::new(Some(|| DurabilityError::RootUnavailable)),
                    activity: false,
                    retry: false,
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
