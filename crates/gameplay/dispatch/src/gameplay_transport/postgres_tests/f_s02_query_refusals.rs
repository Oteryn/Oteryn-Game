use super::{
    party_membership_fixtures::read_live_frame, party_skull_fixtures::icon_snapshot_revision,
};
use crate::bestiary_postgres_harness::{TestResult, debug};
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::{
    ExactActorRef, FoundationProtocolError, MessageType, decode_wire_envelope,
};
use crate::gameplay_transport::{
    actor_spell::tests::runtime_with_player,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    tcp_tls::write_frame,
    world_spatial::{
        ActorPosition, ChannelEntities, ChannelEntity, VisibleKind, WorldSpatialObservation,
    },
};
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, ClientCommandValue, CommandStatus, decode_command_result,
    encode_client_command,
    party_skull::{COMMAND_TYPE_PARTY_SKULL_QUERY, PartyIcon, PvpStatus, decode_party_icons},
    world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};
use std::{cell::Cell, time::Duration};
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy)]
enum Observation {
    Contended,
    Deadline,
    InvalidState,
    Icons,
}

struct QueryAuthority {
    observation: Observation,
    own: EntityRef,
    status_calls: Cell<usize>,
}

impl QueryAuthority {
    fn error(&self) -> Option<DurabilityError> {
        match self.observation {
            Observation::Contended => Some(DurabilityError::HolderBusy(HolderBusy::deadline())),
            Observation::Deadline => Some(DurabilityError::RootPassDeadlineExceeded),
            Observation::InvalidState => Some(DurabilityError::InvalidStoredState),
            Observation::Icons => None,
        }
    }

    fn baseline() -> WorldSpatialObservation {
        WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        }
    }

    fn own_icon(&self) -> PartyIcon {
        PartyIcon {
            entity: self.own,
            shield: 4,
            skull: 2,
        }
    }
}

impl FreshAdmissionAuthority for QueryAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(Self::baseline())
    }

    async fn observe_visible_entities(&self, _: ExactActorRef) -> Option<ChannelEntities> {
        let baseline = Self::baseline();
        Some(ChannelEntities {
            content_generation: baseline.content_generation,
            observer: self.own.identity,
            entities: vec![ChannelEntity {
                source_icons: Default::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: StepDirection::South,
                kind: VisibleKind::Player,
                identity: self.own.identity,
                generation: self.own.generation,
                position: baseline.actor_position,
                revision: 1,
            }],
            lights: Default::default(),
            observed_at_ms: 0,
        })
    }

    async fn observe_party_icons(
        &self,
        _: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        if let Some(error) = self.error() {
            return Err(error);
        }
        Ok(vec![
            self.own_icon(),
            PartyIcon {
                entity: EntityRef {
                    generation: self.own.generation - 1,
                    ..self.own
                },
                shield: 3,
                skull: 5,
            },
            PartyIcon {
                entity: EntityRef {
                    identity: [0xcc; 16],
                    generation: 1,
                },
                shield: 2,
                skull: 4,
            },
        ])
    }

    async fn observe_pvp_status(&self, _: AdmittedSession) -> Result<PvpStatus, DurabilityError> {
        self.status_calls.set(self.status_calls.get() + 1);
        if let Some(error) = self.error() {
            return Err(error);
        }
        Ok(PvpStatus {
            points_milli: [1000; 3],
            red_limits_milli: [3000, 5000, 10000],
            black_limits_milli: [6000, 10000, 20000],
            skull: 3,
            remaining_ms: 60_000,
            situations: Vec::new(),
        })
    }
}

fn run_queries(
    observation: Observation,
    expected_error: Option<FoundationProtocolError>,
    query: impl AsyncFnOnce(&mut tokio::io::DuplexStream, &QueryAuthority, u64) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            crate::bestiary_postgres_harness::runtime()
                .map_err(debug)?
                .block_on(async {
                    let (runtime, actor, session) = runtime_with_player(31);
                    let mut admitted = AdmittedSession {
                        game_session_id: session,
                        world_id: runtime.binding().world_id(),
                        channel_id: runtime.binding().channel_id().ok_or("channel")?,
                        runtime_actor: Some(actor),
                        first_entry: FirstEntryOutcome::Positioned,
                        controller: None,
                        continuity: SessionContinuity::FRESH,
                        item_fence: None,
                    };
                    admitted.continuity.connection_generation = 2;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[6, 42, 134],
                    )
                    .ok_or("party skull capabilities")?;
                    let generation = admitted.continuity.connection_generation;
                    let authority = QueryAuthority {
                        observation,
                        own: EntityRef {
                            identity: actor.placement_identity(),
                            generation: 2,
                        },
                        status_calls: Cell::new(0),
                    };
                    let (mut server, mut client) = tokio::io::duplex(32_768);
                    let serving = async {
                        serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await
                    };
                    let driving = async {
                        icon_snapshot_revision(&mut client, generation).await?;
                        query(&mut client, &authority, generation).await?;
                        client.shutdown().await?;
                        Ok::<_, Box<dyn std::error::Error>>(())
                    };
                    let (end, result) = tokio::time::timeout(Duration::from_secs(15), async {
                        tokio::join!(Box::pin(serving), Box::pin(driving))
                    })
                    .await?;
                    result?;
                    match (end, expected_error) {
                        (ConnectionEnd::AdmittedThenDisconnected(_), None) => {}
                        (ConnectionEnd::AdmittedThenClosed(_, actual), Some(expected)) => {
                            assert_eq!(actual, expected);
                        }
                        other => return Err(format!("unexpected connection end: {other:?}").into()),
                    }
                    TestResult::Ok(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "party skull connection thread panicked")?
        .map_err(Into::into)
}

async fn send_query(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
    command_id: u64,
    payload: &[u8],
) -> TestResult {
    let request = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_PARTY_SKULL_QUERY,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &request).await?;
    Ok(())
}

async fn read_result(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
    command_id: u64,
    expected_status: CommandStatus,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_live_frame(client, generation).await?;
        let env = decode_wire_envelope(&frame).map_err(debug)?;
        assert_eq!(env.connection_generation(), generation);
        match env.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(env.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, expected_status);
                return Ok(result.payload.to_vec());
            }
            MessageType::ProtocolError => {
                return Err("party skull query returned a protocol error".into());
            }
            _ => {}
        }
    }
}

fn assert_refusal(observation: Observation, refusal: &'static [u8]) -> TestResult {
    run_queries(
        observation,
        None,
        async move |client, authority, generation| {
            for (command_id, payload) in [(1, &[][..]), (2, &[8, 1][..])] {
                send_query(client, generation, command_id, payload).await?;
                let reply =
                    read_result(client, generation, command_id, CommandStatus::Rejected).await?;
                assert_eq!(reply, refusal, "query payload {payload:?}");
            }
            assert_eq!(authority.status_calls.get(), 1);
            Ok(())
        },
    )
}

#[test]
fn party_skull_holder_contention_returns_busy() -> TestResult {
    assert_refusal(Observation::Contended, COMMAND_BUSY_REFUSAL)
}

#[test]
fn party_skull_durable_deadline_returns_busy() -> TestResult {
    assert_refusal(Observation::Deadline, COMMAND_BUSY_REFUSAL)
}

#[test]
fn party_skull_invalid_durable_state_returns_generic_rejection() -> TestResult {
    assert_refusal(Observation::InvalidState, &[])
}

#[test]
fn party_skull_query_omits_hidden_players_and_stale_incarnations() -> TestResult {
    run_queries(
        Observation::Icons,
        None,
        async |client, authority, generation| {
            send_query(client, generation, 1, &[]).await?;
            let reply = read_result(client, generation, 1, CommandStatus::Accepted).await?;
            assert_eq!(
                decode_party_icons(&reply).map_err(debug)?,
                [authority.own_icon()]
            );
            Ok(())
        },
    )
}

#[test]
fn party_skull_old_connection_query_does_not_observe_own_pvp() -> TestResult {
    run_queries(
        Observation::Icons,
        Some(FoundationProtocolError::StaleConnectionGeneration),
        async |client, authority, generation| {
            send_query(client, generation - 1, 1, &[8, 1]).await?;
            loop {
                let frame = read_live_frame(client, generation).await?;
                let env = decode_wire_envelope(&frame).map_err(debug)?;
                assert_eq!(env.connection_generation(), generation);
                match env.message_type() {
                    MessageType::ProtocolError => break,
                    MessageType::CommandResult => {
                        return Err("a stale generation received a PvP command result".into());
                    }
                    _ => {}
                }
            }
            assert_eq!(authority.status_calls.get(), 0);
            Ok(())
        },
    )
}
