use super::TestResult;
use super::fixture::{debug, id, join_two};
use crate::durability::DurabilityError;
use crate::foundation::{ExactActorRef, GameSessionId, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use oteryn_protocol_oteryn::attack::{self, ActorCombatState, AttackIntentDisposition, FightModes};
use oteryn_protocol_oteryn::pvp_expert::{self as expert, ExpertFightModes, ExpertMode};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, WorldSpatialObservation};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};
use std::cell::Cell;
use tokio::io::AsyncWriteExt;

#[derive(Default)]
struct ModeOwner {
    state: Cell<ExpertFightModes>,
    calls: Cell<usize>,
}

impl FreshAdmissionAuthority for ModeOwner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            actor_position: ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
            content_generation: [42; 32],
        })
    }

    async fn observe_combat_state(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<ActorCombatState> {
        Some(ActorCombatState {
            target: None,
            modes: self.state.get().modes,
            in_fight: false,
        })
    }

    async fn observe_expert_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<ExpertFightModes> {
        Some(self.state.get())
    }

    async fn fight_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        modes: FightModes,
    ) -> AttackIntentDisposition {
        self.calls.set(self.calls.get() + 1);
        self.state.set(ExpertFightModes {
            modes,
            ..self.state.get()
        });
        AttackIntentDisposition::Ok
    }

    async fn expert_fight_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        self.calls.set(self.calls.get() + 1);
        match modes.expert {
            ExpertMode::WhiteHand => Err(DurabilityError::RootNotReady),
            ExpertMode::YellowHand => Err(DurabilityError::RootPassDeadlineExceeded),
            ExpertMode::RedFist => Err(DurabilityError::InvalidStoredState),
            ExpertMode::Dove => {
                self.state.set(modes);
                Ok(AttackIntentDisposition::Ok)
            }
        }
    }
}

#[test]
fn f_s08_mode_route_refuses_errors_and_shares_the_legacy_rate_limit() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|error| error.to_string())?
                .block_on(check_mode_refusals())
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "S08 mode route thread panicked")?
        .map_err(Into::into)
}

async fn check_mode_refusals() -> TestResult {
    let owner = ModeOwner::default();
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let channel_id = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let mut admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&id(50)).map_err(debug)?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 17, 21, 87])
            .ok_or("expert capabilities did not negotiate")?;

    let legacy_kind = attack::COMMAND_TYPE_FIGHT_MODES_INTENT;
    let expert_kind = expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT;
    let accepted = attack::encode_attack_intent_result(AttackIntentDisposition::Ok);
    let refused = attack::encode_attack_intent_result(AttackIntentDisposition::Rejected);
    let original = ExpertFightModes::default();
    let mut intents = vec![(expert_kind, vec![0xff], CommandStatus::Rejected, Vec::new())];
    for (mode, payload) in [
        (ExpertMode::WhiteHand, refused.clone()),
        (ExpertMode::YellowHand, refused),
        (ExpertMode::RedFist, Vec::new()),
    ] {
        intents.push((
            expert_kind,
            expert::encode_expert_fight_modes(&ExpertFightModes {
                expert: mode,
                ..original
            }),
            CommandStatus::Rejected,
            payload,
        ));
    }
    // Four expert requests have used the window. Filling it with legacy
    // requests must leave no slot for an otherwise valid expert mode update.
    for _ in 4..25 {
        intents.push((
            legacy_kind,
            attack::encode_fight_modes_intent(&original.modes),
            CommandStatus::Accepted,
            accepted.clone(),
        ));
    }
    intents.push((
        expert_kind,
        expert::encode_expert_fight_modes(&ExpertFightModes {
            modes: FightModes {
                secure: !original.modes.secure,
                ..original.modes
            },
            ..original
        }),
        CommandStatus::Rejected,
        Vec::new(),
    ));
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
    let drive = async {
        for (offset, (kind, payload, status, reply)) in intents.into_iter().enumerate() {
            let ordinal = u64::try_from(offset)? + 1;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: ordinal,
                    command_type: kind,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            loop {
                let frame = super::item_look_fixtures::read_frame(&mut client).await?;
                let env = decode_wire_envelope(&frame).map_err(debug)?;
                if env.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(env.payload()).map_err(debug)?;
                    assert_ne!(delta.domain_id, expert::STATE_DOMAIN_EXPERT_FIGHT_MODES);
                }
                if env.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(env.payload()).map_err(debug)?;
                    assert_eq!(
                        (result.command_id, result.status, result.payload),
                        (ordinal, status, reply.as_slice()),
                        "mode intent {ordinal}"
                    );
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) =
        tokio::time::timeout(std::time::Duration::from_secs(5), join_two(serve, drive)).await?;
    result?;
    assert_eq!(owner.calls.get(), 24);
    assert_eq!(owner.state.get(), original);
    Ok(())
}
