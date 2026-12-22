//! NBREL3: a refused guard consumes only its reserved command, never the session.
use super::*;
use crate::durability::DurabilityError;
use crate::gameplay_transport::item_view::{InventoryItems, ViewItem};
use crate::gameplay_transport::world_spatial::decode_step_result;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatSpeechMode,
    decode_chat_intent_result, encode_chat_intent,
};
use oteryn_protocol_oteryn::cyclopedia_character::{
    CAPABILITY_CYCLOPEDIA_CHARACTER_V1, COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, CharacterTab,
};
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_refusal_detail,
};

struct GuardAuthority {
    movement: StepAuthority,
    combat_fault: Option<u64>,
    combat_changes: Cell<u32>,
    failure: Cell<Option<fn() -> DurabilityError>>,
    activity: bool,
    ordinary_activity: bool,
    training_calls: Cell<usize>,
    retry: bool,
    training_unavailable: Cell<bool>,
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
    ) -> Option<Vec<(oteryn_protocol_oteryn::item_view::EquipmentSlot, ViewItem)>> {
        Some(Vec::new())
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

    async fn training_activity(&self, _: AdmittedSession, _: u32) -> Option<bool> {
        self.training_calls.set(self.training_calls.get() + 1);
        (!self.training_unavailable.replace(false)).then_some(true)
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

    async fn activity_scope_snapshot(
        &self,
        _: AdmittedSession,
    ) -> Result<ActivityScopeProjection, ()> {
        if self.ordinary_activity {
            // A different owner acquires the holder after the admission read.
            self.failure.set(Some(|| DurabilityError::RootNotReady));
            Ok(ActivityScopeProjection::Ordinary)
        } else {
            Ok(ActivityScopeProjection::Unclassified)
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
        id: u64,
        _: Option<WireEntityRef>,
    ) -> AttackIntentDisposition {
        if self.combat_fault == Some(id) {
            AttackIntentDisposition::Rejected
        } else {
            self.combat_changes.set(self.combat_changes.get() + 1);
            AttackIntentDisposition::Ok
        }
    }

    async fn attack_target_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        id: u64,
        target: Option<WireEntityRef>,
    ) -> Result<AttackIntentDisposition, RefusalDetail> {
        if self.combat_fault == Some(id) {
            Err(RefusalDetail::Busy)
        } else {
            Ok(self.attack_target(actor, session, id, target).await)
        }
    }

    async fn expert_fight_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        id: u64,
        _: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        if self.combat_fault == Some(id) {
            Err(DurabilityError::RootPassDeadlineExceeded)
        } else {
            self.combat_changes.set(self.combat_changes.get() + 1);
            Ok(AttackIntentDisposition::Ok)
        }
    }

    async fn fight_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: FightModes,
    ) -> AttackIntentDisposition {
        self.combat_changes.set(self.combat_changes.get() + 1);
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
        assert_eq!(payload, [CharacterTab::GeneralStats as u8, 0, 0, 1]);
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
                let forge = crate::gameplay_transport::item_forge::is_command(command_type);
                use oteryn_protocol_oteryn::forge_world_open as forge;
                let forge_open = command_type == forge::COMMAND_TYPE_FORGE_WORLD_OPEN;
                let achievement_filter = command_type
                    == oteryn_protocol_oteryn::cyclopedia_character::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER;
                let refused = if forge_open {
                    let payload = forge::Request {
                        x: 101,
                        y: 100,
                        z: 7,
                        stack_index: 0,
                        item_type_id: forge::FORGE_ITEM_TYPE_IDS[0],
                    }.encode();
                    oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue {
                            command_id: 1,
                            command_type,
                            payload: &payload,
                        },
                    )?
                } else if command_type == COMMAND_TYPE_CHAT_INTENT {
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
                } else if command_type == COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB {
                    oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue {
                            command_id: 1,
                            command_type,
                            payload: &[CharacterTab::GeneralStats as u8],
                        },
                    )?
                } else if forge || achievement_filter {
                    use oteryn_protocol_oteryn::item_forge::{self as wire, Operation, Request};

                    let payload = if command_type == wire::COMMAND_TYPE_ITEM_FORGE {
                        Request {
                            operation: Operation::DustLimit,
                            occurrence: uuid_v7(0x66),
                            first_item: None,
                            second_item: None,
                            boost: false,
                            protect: false,
                            history_limit: 0,
                        }.encode().ok_or("valid Forge mutation")?.to_vec()
                    } else if achievement_filter {
                        vec![0, 0]
                    } else {
                        Vec::new()
                    };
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
                let requires_selected = expert
                    || forge_open
                    || forge
                    || achievement_filter
                    || command_type == COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
                    || command_type == oteryn_protocol_oteryn::arena::COMMAND_TYPE_ARENA_MATCH
                    || command_type == oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY;
                let offered = crate::gameplay_transport::prey::offered(
                    if requires_selected {
                        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
                    } else {
                        crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES
                    },
                    command_type == oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY,
                );
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(&offered, capabilities).ok_or("capability selection")?;
                if requires_selected {
                    assert!(admitted.continuity.selected_capabilities.command_selected(command_type));
                }
                if house {
                    place_in_house(&mut admitted)?;
                }
                let step = u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
                let selected = admitted.continuity.selected_capabilities.command_selected(command_type);
                for (activity, training_unavailable) in [(false, false), (true, false), (false, true)] {
                    if !transient && training_unavailable {
                        continue;
                    }
                    if command_type == COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB && !activity {
                        continue;
                    }
                    let authority = GuardAuthority {
                        combat_fault: None,
                        combat_changes: Cell::new(0),
                        movement: StepAuthority {
                            steps: RefCell::new(Vec::new()),
                            tutorial_notices: Default::default(),
                        },
                        failure: Cell::new((!training_unavailable).then_some(failure)),
                        activity,
                        ordinary_activity: false,
                        training_calls: Cell::new(0),
                        retry: false,
                        training_unavailable: Cell::new(training_unavailable),
                        commands: Default::default(),
                    };
                    let (end, frames) = drive_session(
                        &authority,
                        admitted,
                        &[
                            refused.clone(),
                            refused.clone(),
                            command(1, 2, step, StepDirection::North),
                            command(1, 3, step, StepDirection::North),
                        ][..if selected { 3 } else { 4 }],
                    )
                    .await?;
                    let results: Vec<_> = frames
                        .iter()
                        .map(|frame| decode_wire_envelope(frame))
                        .collect::<Result<Vec<_>, _>>()?
                        .into_iter()
                        .filter(|envelope| envelope.message_type() == MessageType::CommandResult)
                        .collect();
                    if training_unavailable && !house {
                        assert!(
                            matches!(end, ConnectionEnd::AdmittedThenControlLost(_)),
                            "{end:?}"
                        );
                        assert_eq!(results.len(), if selected { 0 } else { 2 });
                        assert!(authority.movement.steps.borrow().is_empty());
                        assert!(!authority.training_unavailable.get());
                        let ordinal = if selected { 1 } else { 2 };
                        let reference = crate::foundation::CommandRef::new(
                            admitted.game_session_id, crate::foundation::CommandId::new(ordinal)?,
                        );
                        assert!(authority.commands.pending_reconciliation(reference));
                        continue;
                    }
                    assert!(
                        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                        "{end:?}"
                    );
                    if forge && transient {
                        let sequences: Vec<_> = results.iter().map(|envelope| envelope.server_sequence()).collect();
                        assert!(sequences.windows(2).all(|pair| pair[1] == pair[0] + 1));
                    }
                    let results: Vec<_> = results
                        .into_iter()
                        .map(|envelope| {
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if transient {
                        assert_eq!(
                            results.len(),
                            if selected { 3 } else { 4 },
                            "busy guard must keep the command stream open"
                        );
                        assert_eq!(results[0].command_id, 1);
                        let accepted = forge_open
                            || command_type == oteryn_protocol_oteryn::arena::COMMAND_TYPE_ARENA_MATCH;
                        assert_eq!(
                            results[0].status,
                            if accepted { CommandStatus::Accepted } else { CommandStatus::Rejected },
                            "deferred guard result, payload={:?}",
                            results[0].payload,
                        );
                        match command_type {
                            oteryn_protocol_oteryn::arena::COMMAND_TYPE_ARENA_MATCH => {
                                use oteryn_protocol_oteryn::arena::{ArenaDisposition, decode_match_result};
                                assert_eq!(
                                    decode_match_result(results[0].payload).map(|result| result.disposition),
                                    Ok(ArenaDisposition::Busy),
                                );
                            }
                            forge::COMMAND_TYPE_FORGE_WORLD_OPEN => {
                                assert_eq!(results[0].payload, &forge::Status::Busy.encode());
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
                            oteryn_protocol_oteryn::prey::COMMAND_TYPE_PREY => {
                                assert_eq!(results[0].payload, oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL);
                            }
                            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB => {
                                assert_eq!(
                                    results[0].payload,
                                    oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL,
                                    "Cyclopedia General Stats refusal receipt with activity guard={activity}"
                                );
                            }
                            oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY
                            | oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE
                                if capabilities.contains(&CAPABILITY_REFUSAL_DETAIL_V1) => {
                                assert_eq!(
                                    results[0].payload,
                                    oteryn_protocol_oteryn::item_forge::RefusalReason::Busy.encode(),
                                );
                            }
                            _ => assert!(results[0].payload.is_empty()),
                        }
                        assert_eq!(results[1].command_id, 1);
                        assert_eq!(results[1].status, CommandStatus::DuplicateReplay);
                        assert_eq!(results[1].payload, results[0].payload);
                        if !selected {
                            // This is a fresh STEP. An unselected first command
                            // leaves the injected guard failure for it to consume.
                            assert_eq!(results[2].command_id, 2);
                            assert_eq!(results[2].status, CommandStatus::Rejected);
                            assert_eq!(decode_step_result(results[2].payload), Ok(StepDisposition::Rejected));
                        }
                        let next = &results[results.len() - 1];
                        assert_eq!(next.command_id, if selected { 2 } else { 3 });
                        assert_eq!(next.status, CommandStatus::Accepted);
                        let (step_payload, detail) = split_refusal_detail(next.payload)
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!(
                            detail,
                            capabilities
                                .contains(&CAPABILITY_REFUSAL_DETAIL_V1)
                                .then_some(RefusalDetail::NotPossible)
                        );
                        assert_eq!(decode_step_result(step_payload), Ok(StepDisposition::Blocked));
                        assert_eq!(*authority.movement.steps.borrow(), [StepDirection::North]);
                    } else {
                        assert!(results.is_empty(), "a hard guard failure must leave the ordinal unanswered");
                        assert!(authority.movement.steps.borrow().is_empty());
                        assert!(authority.failure.get().is_none(), "guard must consume the injected failure");
                        let reference = crate::foundation::CommandRef::new(
                            admitted.game_session_id, crate::foundation::CommandId::new(1)?,
                        );
                        assert!(authority.commands.pending_reconciliation(reference));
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
fn ordinary_input_runs_when_the_holder_is_taken_after_join() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let authority = GuardAuthority {
                    movement: StepAuthority {
                        steps: RefCell::new(Vec::new()),
                        tutorial_notices: Default::default(),
                    },
                    combat_fault: None,
                    combat_changes: Cell::new(0),
                    failure: Cell::new(None),
                    activity: true,
                    ordinary_activity: true,
                    training_calls: Cell::new(0),
                    retry: false,
                    training_unavailable: Cell::new(false),
                    commands: Default::default(),
                };
                let (end, _) = drive_session(
                    &authority,
                    positioned()?,
                    &[command(
                        1,
                        1,
                        u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                        StepDirection::East,
                    )],
                )
                .await?;
                assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
                assert_eq!(*authority.movement.steps.borrow(), [StepDirection::East]);
                assert!(
                    authority.failure.get().is_some(),
                    "command tried to acquire the busy holder"
                );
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
        || DurabilityError::RootNotReady,
        true,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        false,
    )
}

#[test]
fn house_transfer_guard_fence_mismatch_sequences_a_typed_rejection() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::Unavailable,
        true,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &[],
        false,
    )
}

#[test]
fn achievement_filter_guard_unavailability_sequences_a_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        achievements::{
            CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
        },
    };
    guard_case(
        || DurabilityError::Unavailable,
        true,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
        &[
            CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
        ],
        false,
    )
}

#[test]
fn hard_guard_failure_disconnects_with_the_ordinal_pending() -> Result<(), Box<dyn Error>> {
    for house in [false, true] {
        guard_case(
            || DurabilityError::RootTaskFailed,
            false,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &[],
            house,
        )?;
    }
    Ok(())
}

#[test]
fn selected_chat_guard_deferral_returns_typed_rejection() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootNotReady,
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

#[path = "guard_deferral/close_tests.rs"]
mod close_tests;
