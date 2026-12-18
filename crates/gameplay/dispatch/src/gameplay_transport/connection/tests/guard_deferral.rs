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
                                        disposition: ChatDisposition::ChatUnavailable,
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

#[test]
fn unselected_chat_and_unknown_command_keep_empty_guard_rejection() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootNotReady,
        true,
        COMMAND_TYPE_CHAT_INTENT,
        &[],
        false,
    )?;
    guard_case(
        || DurabilityError::RootNotReady,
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
        || DurabilityError::RootNotReady,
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
    // An unknown House receipt still guards the step; the non-House commands never wait.
    ordinary_commands_with_house_flag(None)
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
                    combat_fault: None,
                    combat_changes: Cell::new(0),
                    movement: StepAuthority {
                        steps: RefCell::new(Vec::new()),
                        tutorial_notices: Default::default(),
                    },
                    failure: Cell::new(Some(|| DurabilityError::RootNotReady)),
                    activity: false,
                    ordinary_activity: false,
                    training_calls: Cell::new(0),
                    retry: false,
                    training_unavailable: Cell::new(false),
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
                        vec![cyclopedia::CharacterTab::GeneralStats as u8, 0, 0, 1],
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
                let step = if pending.is_none() {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                };
                assert_eq!(
                    results,
                    [
                        (1, step),
                        (2, CommandStatus::Accepted),
                        (3, CommandStatus::Accepted),
                        (4, CommandStatus::Accepted),
                    ]
                );
                if pending.is_none() {
                    assert!(authority.movement.steps.borrow().is_empty());
                    assert!(
                        authority.failure.get().is_none(),
                        "House guard was not called"
                    );
                } else {
                    assert_eq!(*authority.movement.steps.borrow(), [StepDirection::East]);
                    assert!(authority.failure.get().is_some(), "busy guard was called");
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
fn cyclopedia_general_stats_guard_busy_returns_typed_refusal() -> Result<(), Box<dyn Error>> {
    guard_case(
        || DurabilityError::RootNotReady,
        true,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
        &[CAPABILITY_CYCLOPEDIA_CHARACTER_V1],
        false,
    )
}

#[test]
fn selected_forge_guard_error_keeps_the_domain_reply_in_channel_and_house()
-> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{forge_world_open, item_forge};
    for house in [false, true] {
        guard_case(
            || DurabilityError::Unavailable,
            true,
            forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN,
            &[
                4,
                6,
                12,
                14,
                item_forge::CAPABILITY_ITEM_FORGE_V1,
                forge_world_open::CAPABILITY_FORGE_WORLD_OPEN_V1,
            ],
            house,
        )?;
    }
    Ok(())
}

#[test]
fn selected_expert_mode_guard_deferral_returns_retryable_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{attack::CAPABILITY_ATTACK_V1, pvp_expert::*};
    guard_case(
        || DurabilityError::RootNotReady,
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
fn guard_deferral_returns_typed_retryable_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::arena::{CAPABILITY_ARENA_V1, COMMAND_TYPE_ARENA_MATCH};
    guard_case(
        || DurabilityError::RootNotReady,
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
        || DurabilityError::RootNotReady,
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
fn every_registered_command_is_refused_by_both_guards() -> Result<(), Box<dyn Error>> {
    use crate::gameplay_transport::capabilities::OfferedCapability;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, capability_tables::GATED, encode_client_command,
        house_transfer::COMMAND_TYPE_HOUSE_TRANSFER, world_spatial::encode_step_intent,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let command_types = [COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, COMMAND_TYPE_HOUSE_TRANSFER]
                    .into_iter()
                    .chain(super::super::serve::REGISTERED_ROUTES.iter().map(|&(kind, _)| kind));
                let mut mismatches = Vec::new();
                use oteryn_protocol_oteryn::{quick_loot, store};
                // Commands whose unavailable refusal carries no payload, outside and inside a House.
                let empty_refusal = [
                    oteryn_protocol_oteryn::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    oteryn_protocol_oteryn::cyclopedia_character::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
                    oteryn_protocol_oteryn::house_podium::COMMAND_PROJECTION,
                    oteryn_protocol_oteryn::house_podium::COMMAND_QUERY,
                    oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY,
                    oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE,
                    oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION,
                    oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_ROW_ACTION,
                    oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
                    quick_loot::COMMAND_TYPE_QUICK_LOOT,
                    quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
                    quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE,
                    quick_loot::COMMAND_TYPE_QUICK_LOOT_V2,
                    store::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
                    store::COMMAND_TYPE_STORE_HISTORY_PAGE,
                    store::COMMAND_TYPE_STORE_INBOX_CLAIM,
                    store::COMMAND_TYPE_STORE_PURCHASE,
                    store::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE,
                    store::browse::COMMAND_TYPE,
                    store::browse::COMMAND_TYPE_BANNERS,
                    store::browse::COMMAND_TYPE_RECENT,
                    store::cosmetic_tokens::BALANCE,
                    store::cosmetic_tokens::PURCHASE,
                    store::COMMAND_TYPE_NAME_INPUT,
                ];
                let empty_house_refusal = [
                    oteryn_protocol_oteryn::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT,
                    oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY,
                    oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE,
                    oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY,
                ];
                let house_deferred = [
                    oteryn_protocol_oteryn::house_podium::COMMAND_PROJECTION,
                    oteryn_protocol_oteryn::house_podium::COMMAND_QUERY,
                    oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                ];
                let forge_busy = oteryn_protocol_oteryn::forge_world_open::Status::Busy.encode();
                for command_type in command_types {
                    // Select the owners of this command without enabling unrelated snapshot domains.
                    let mut supported: Vec<_> = GATED.iter()
                        .filter(|(_, commands, _)| commands.contains(&command_type))
                        .map(|&(id, _, _)| id)
                        .collect();
                    // Forge world open also requires the Item Forge capability.
                    if command_type == oteryn_protocol_oteryn::forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN {
                        supported.push(oteryn_protocol_oteryn::item_forge::CAPABILITY_ITEM_FORGE_V1);
                        supported.sort_unstable();
                    }
                    let offered: Vec<_> = supported.iter()
                        .map(|&id| OfferedCapability { id, requires: &[] })
                        .collect();
                    let mut admitted = positioned()?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(&offered, &supported).ok_or("capability selection")?;
                    assert!(admitted.continuity.selected_capabilities.command_selected(command_type));
                    let step = encode_step_intent(StepDirection::East);
                    let forge_open = oteryn_protocol_oteryn::forge_world_open::Request {
                        x: 0,
                        y: 0,
                        z: 7,
                        stack_index: 0,
                        item_type_id: 0,
                    }
                    .encode();
                    let bytes = encode_client_command(1, &ClientCommandValue {
                        command_id: 1,
                        command_type,
                        payload: match command_type {
                            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => &step,
                            oteryn_protocol_oteryn::forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN => &forge_open,
                            _ => &[],
                        },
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
                                failure: Cell::new(Some(|| DurabilityError::RootNotReady)),
                                combat_fault: None,
                                combat_changes: Cell::new(0),
                                activity,
                                ordinary_activity: false,
                                training_calls: Cell::new(0),
                                retry: false,
                                training_unavailable: Cell::new(false),
                                commands: Default::default(),
                            };
                            let (end, frames) = drive_session(&authority, admitted, std::slice::from_ref(&bytes)).await?;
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
                            // Each command answers exactly once with its own typed refusal for
                            // an unavailable guard; none executes.
                            let refused = if house_deferred.contains(&command_type) && house {
                                // A House item move or podium read is left undispatched and the
                                // connection ends, so the client replays it.
                                // The empty podium query payload is malformed once it is inspected.
                                results.is_empty()
                                    && if command_type == oteryn_protocol_oteryn::house_podium::COMMAND_QUERY {
                                        matches!(
                                            end,
                                            ConnectionEnd::AdmittedThenClosed(
                                                _,
                                                crate::foundation::FoundationProtocolError::MalformedEnvelope
                                            )
                                        )
                                    } else {
                                        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_))
                                    }
                            } else {
                                let expected_accepted = match command_type {
                                    kind if kind == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL) && !house => Some(&[11][..]),
                                    oteryn_protocol_oteryn::house_rotation::COMMAND if !house => Some(&[1, 8, 6][..]),
                                    oteryn_protocol_oteryn::forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN => Some(&forge_busy[..]),
                                    _ => None,
                                };
                                matches!(
                                    results.as_slice(),
                                    [(1, status, payload)] if match expected_accepted {
                                        Some(expected) => *status == CommandStatus::Accepted && *payload == expected,
                                        None => *status == CommandStatus::Rejected
                                            && payload.is_empty()
                                                == if house { &empty_house_refusal[..] } else { &empty_refusal[..] }
                                                    .contains(&command_type),
                                    }
                                )
                            };
                            if !refused {
                                mismatches.push(format!(
                                    "command {command_type}, House={house}, activity guard={activity}: {results:?} {end:?}"
                                ));
                            }
                        }
                    }
                }
                assert!(mismatches.is_empty(), "{mismatches:#?}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "guard table test thread panicked")?
        .map_err(Into::into)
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
                    "RootNotReady",
                    (|| DurabilityError::RootNotReady) as fn() -> DurabilityError,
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
                            combat_fault: None,
                            combat_changes: Cell::new(0),
                            movement: StepAuthority {
                                steps: RefCell::new(Vec::new()),
                                tutorial_notices: Default::default(),
                            },
                            failure: Cell::new(Some(failure)),
                            activity,
                            ordinary_activity: false,
                            training_calls: Cell::new(0),
                            retry: true,
                            training_unavailable: Cell::new(false),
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
fn forge_guard_contention_gets_a_typed_sequenced_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::item_forge::{
        COMMAND_TYPE_FORGE_DUST_QUERY, COMMAND_TYPE_ITEM_FORGE,
    };

    for command in [COMMAND_TYPE_ITEM_FORGE, COMMAND_TYPE_FORGE_DUST_QUERY] {
        for capabilities in [&[4, 6, 12, 14, 66, 152][..], &[4, 6, 12, 14, 152][..]] {
            for house in [false, true] {
                for failure in [
                    (|| DurabilityError::RootNotReady) as fn() -> DurabilityError,
                    || DurabilityError::RootPassDeadlineExceeded,
                    || DurabilityError::Unavailable,
                ] {
                    guard_case(failure, true, command, capabilities, house)?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn forge_guard_without_commit_evidence_keeps_the_ordinal_pending() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::item_forge::{
        COMMAND_TYPE_FORGE_DUST_QUERY, COMMAND_TYPE_ITEM_FORGE,
    };

    for command in [COMMAND_TYPE_ITEM_FORGE, COMMAND_TYPE_FORGE_DUST_QUERY] {
        for house in [false, true] {
            for outcome in [
                (|| DurabilityError::CommitOutcomeUnknown) as fn() -> DurabilityError,
                || DurabilityError::RootTaskFailed,
                || DurabilityError::InvalidStoredState,
            ] {
                guard_case(outcome, false, command, &[4, 6, 12, 14, 66, 152], house)?;
            }
        }
    }
    Ok(())
}

#[test]
fn retained_reply_suppresses_private_data_but_preserves_committed_step()
-> Result<(), Box<dyn Error>> {
    use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, cyclopedia_character as cyclopedia, decode_command_result,
        encode_client_command, world_spatial::encode_step_intent,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                for capability_loss in [true, false] {
                    let authority = GuardAuthority {
                        combat_fault: None,
                        combat_changes: Cell::new(0),
                        movement: StepAuthority {
                            steps: RefCell::new(Vec::new()),
                            tutorial_notices: Default::default(),
                        },
                        failure: Cell::new(None),
                        activity: false,
                        ordinary_activity: false,
                        training_calls: Cell::new(0),
                        retry: false,
                        training_unavailable: Cell::new(false),
                        commands: Default::default(),
                    };
                    let mut admitted = positioned()?;
                    admitted.item_fence = Some(CurrentCharacterItemFence {
                        character_id: crate::domain::CharacterId::from_bytes(CHARACTER)
                            .map_err(|error| format!("{error:?}"))?,
                        game_session_id: admitted.game_session_id,
                        connection_generation: ConnectionGeneration::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                        character_lease_generation: 1,
                        runtime_scope: RuntimeScopeRefV1::channel(admitted.world_id, admitted.channel_id),
                        scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                    });
                    let (command_type, payload) = if capability_loss {
                        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                            &[cyclopedia::CAPABILITY_CYCLOPEDIA_CHARACTER_V1],
                        )
                        .ok_or("Cyclopedia capability")?;
                        (
                            cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                            vec![cyclopedia::CharacterTab::GeneralStats as u8, 0, 0, 1],
                        )
                    } else {
                        (
                            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                            encode_step_intent(StepDirection::East),
                        )
                    };
                    assert!(admitted.continuity.selected_capabilities.command_selected(command_type));
                    let original = encode_client_command(
                        1,
                        &ClientCommandValue { command_id: 1, command_type, payload: &payload },
                    )?;
                    let (end, replies) = drive_session(&authority, admitted, &[original]).await?;
                    let ConnectionEnd::AdmittedThenDisconnected(mut resumed) = end else {
                        return Err("original connection did not finish with continuity".into());
                    };
                    let original = replies.iter()
                        .find_map(|frame| decode_wire_envelope(frame).ok().filter(|envelope| envelope.message_type() == MessageType::CommandResult))
                        .ok_or("original result envelope")?;
                    let original_result = decode_command_result(original.payload())?;
                    assert_eq!(original_result.status, CommandStatus::Accepted);
                    assert!(!original_result.payload.is_empty());

                    resumed.continuity.connection_generation = 2;
                    let fence = resumed.item_fence.as_mut().ok_or("durable fence")?;
                    fence.connection_generation = ConnectionGeneration::new(2)
                        .map_err(|error| format!("{error:?}"))?;
                    if capability_loss {
                        resumed.continuity.selected_capabilities = SelectedCapabilities::NONE;
                    }
                    // A different, ungated replacement cannot authorize the original payload.
                    let replay = command(2, 1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT.into(), StepDirection::North);
                    let expected_sequence = resumed.continuity.server_sequence + 1;
                    let (end, replies) = drive_session(&authority, resumed, &[replay]).await?;
                    let replay = decode_wire_envelope(replies.last().ok_or("replay reply")?)?;
                    let result = decode_command_result(replay.payload())?;
                    assert_eq!(result.command_id, 1);
                    assert_eq!(result.status, CommandStatus::DuplicateReplay);
                    if capability_loss {
                        assert!(result.payload.is_empty());
                    } else {
                        assert_eq!(result.payload, original_result.payload);
                    }
                    assert_eq!(replay.server_sequence(), expected_sequence);
                    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(session) if session.continuity.next_command_id == 2));
                    assert_eq!(authority.movement.steps.borrow().len(), usize::from(!capability_loss));
                }
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "replay authorization test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn attack_target_rate_limit_and_root_busy_have_distinct_replies() -> Result<(), Box<dyn Error>> {
    combat_refusal_case(false)
}

#[test]
fn expert_mode_busy_and_rate_limit_have_distinct_replies() -> Result<(), Box<dyn Error>> {
    combat_refusal_case(true)
}

fn combat_refusal_case(expert: bool) -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{
        ClientCommandValue, attack, pvp_expert,
        refusal_detail::{CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, append_command_refusal_detail},
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async {
                tokio::time::pause();
                let (kind, payload, limit) = if expert {
                    (
                        pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                        pvp_expert::encode_expert_fight_modes(&pvp_expert::ExpertFightModes {
                            modes: FightModes::DEFAULT,
                            expert: pvp_expert::ExpertMode::Dove,
                        }),
                        attack::MAX_FIGHT_MODE_CHANGES_PER_SECOND,
                    )
                } else {
                    (
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                        attack::encode_attack_target_intent(Some(&WireEntityRef {
                            identity: uuid_v7(0x66),
                            generation: 1,
                        }))
                        .map_err(|error| format!("{error:?}"))?,
                        attack::MAX_ATTACK_TARGET_CHANGES_PER_SECOND,
                    )
                };
                for selected in [true, false] {
                    let mut admitted = positioned()?;
                    let mut caps = vec![
                        CAPABILITY_WORLD_SPATIAL_ENTITIES,
                        attack::CAPABILITY_ATTACK_V1,
                        pvp_expert::CAPABILITY_PVP_EXPERT_V1,
                        CAPABILITY_REFUSAL_DETAIL_V1,
                    ];
                    if selected {
                        caps.push(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
                    }
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &caps,
                    )
                    .ok_or("combat capability selection")?;
                    if selected {
                        assert!(
                            admitted
                                .continuity
                                .selected_capabilities
                                .contains(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
                        );
                    }
                    let authority = GuardAuthority {
                        combat_fault: Some(1),
                        combat_changes: Cell::new(0),
                        movement: StepAuthority {
                            steps: RefCell::new(Vec::new()),
                            tutorial_notices: Default::default(),
                        },
                        failure: Cell::new(None),
                        activity: false,
                        ordinary_activity: false,
                        training_calls: Cell::new(0),
                        retry: false,
                        training_unavailable: Cell::new(false),
                        commands: Default::default(),
                    };
                    let command = |generation, id, payload: &[u8]| {
                        oteryn_protocol_oteryn::encode_client_command(
                            generation,
                            &ClientCommandValue {
                                command_id: id,
                                command_type: kind,
                                payload,
                            },
                        )
                    };
                    let last = u64::from(limit) + 1;
                    let mut commands = (1..=last)
                        .map(|id| command(1, id, &payload))
                        .collect::<Result<Vec<_>, _>>()?;
                    if expert {
                        commands[1] = oteryn_protocol_oteryn::encode_client_command(
                            1,
                            &ClientCommandValue {
                                command_id: 2,
                                command_type: attack::COMMAND_TYPE_FIGHT_MODES_INTENT,
                                payload: &attack::encode_fight_modes_intent(&FightModes::DEFAULT),
                            },
                        )?;
                    }
                    commands.insert(1, commands[0].clone());
                    commands.push(command(1, last, &payload)?);
                    let (end, frames) = drive_session(&authority, admitted, &commands).await?;
                    let results = combat_command_results(&frames)?;
                    assert_eq!(results.len(), commands.len());
                    assert_eq!(authority.combat_changes.get(), limit - 1);
                    // A root-busy attack target answers Foundation's retryable busy
                    // refusal (b46-fix-pvp-amulet-io); expert modes keep the typed one.
                    let busy = if expert {
                        let mut busy =
                            attack::encode_attack_intent_result(AttackIntentDisposition::Rejected);
                        append_command_refusal_detail(&mut busy, &caps, RefusalDetail::Busy);
                        busy
                    } else {
                        oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec()
                    };
                    let mut limited = Vec::new();
                    append_command_refusal_detail(&mut limited, &caps, RefusalDetail::RateLimited);
                    let last_pair = &results[results.len() - 2..];
                    assert_eq!(
                        [
                            (results[0].status, results[0].payload),
                            (last_pair[0].status, last_pair[0].payload)
                        ],
                        [
                            (CommandStatus::Rejected, busy.as_slice()),
                            (CommandStatus::Rejected, limited.as_slice())
                        ],
                        "root refusal and rate limit",
                    );
                    assert_eq!(
                        (results[1].status, results[1].payload),
                        (CommandStatus::DuplicateReplay, busy.as_slice())
                    );
                    let success = attack::encode_attack_intent_result(AttackIntentDisposition::Ok);
                    for result in &results[2..results.len() - 2] {
                        assert_eq!(
                            (result.status, result.payload),
                            (CommandStatus::Accepted, success.as_slice())
                        );
                    }
                    assert_eq!(
                        (last_pair[1].status, last_pair[1].payload),
                        (CommandStatus::DuplicateReplay, limited.as_slice())
                    );
                    let ConnectionEnd::AdmittedThenDisconnected(mut admitted) = end else {
                        return Err(format!("combat session ended: {end:?}").into());
                    };
                    admitted.continuity.connection_generation = 2;
                    tokio::time::advance(crate::gameplay_transport::attack::ATTACK_INTENT_WINDOW)
                        .await;
                    let (_, frames) = drive_session(
                        &authority,
                        admitted,
                        &[command(2, last + 1, &[0])?, command(2, last + 2, &payload)?],
                    )
                    .await?;
                    let results = combat_command_results(&frames)?;
                    let [malformed, recovered] = results.as_slice() else {
                        return Err("expected malformed and recovered results".into());
                    };
                    let mut invalid = Vec::new();
                    append_command_refusal_detail(
                        &mut invalid,
                        &caps,
                        RefusalDetail::InvalidRequest,
                    );
                    assert_eq!(
                        (malformed.status, malformed.payload),
                        (CommandStatus::Rejected, invalid.as_slice())
                    );
                    assert_eq!(
                        (recovered.status, recovered.payload),
                        (CommandStatus::Accepted, success.as_slice())
                    );
                    assert_eq!(authority.combat_changes.get(), limit);
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "combat refusal test panicked")?
        .map_err(Into::into)
}

fn combat_command_results(
    frames: &[Vec<u8>],
) -> Result<Vec<oteryn_protocol_oteryn::CommandResultView<'_>>, Box<dyn Error>> {
    let mut results = Vec::new();
    for frame in frames {
        let envelope = decode_wire_envelope(frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            results.push(oteryn_protocol_oteryn::decode_command_result(
                envelope.payload(),
            )?);
        }
    }
    Ok(results)
}
