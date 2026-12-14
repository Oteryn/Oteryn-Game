use super::house_transfer_fixtures::{
    RecoverySource, prepare_owned_session_request, resume_same_session,
};
use super::*;
use crate::foundation::{AuthenticatedTransportRefV1, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
    FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, admit_frame, serve_admitted,
};
use crate::gameplay_transport::spell_cooldowns::JoinSnapshotFence;
use crate::gameplay_transport::tcp_tls::FrameReader;
use crate::gameplay_transport::world_spatial::{ChannelEntities, WorldSpatialObservation};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, decode_server_accepted, decode_snapshot_chunk, decode_state_delta,
    encode_client_bootstrap,
};
use tokio::io::{AsyncReadExt, DuplexStream};

#[path = "client_e2e/w20a.rs"]
mod client_e2e;

const SPATIAL: &[u32] = &[6];
const LIGHT: &[u32] = &[6, 19];

// Crystal 201189f8, src/game/game.hpp:963–980 and src/game/game.cpp:9062–9112,
// 9140–9142 give the transition constants, 7-level steps and color 215. The
// boundary instants and payload order below follow Oteryn §11.3.
const DAY: &[u8] = &[8, 150, 8, 16, 250, 1, 24, 215, 1]; // 17:26
const DUSK: &[u8] = &[8, 154, 8, 16, 243, 1, 24, 215, 1]; // 17:30
const NIGHT: &[u8] = &[8, 156, 11, 16, 40, 24, 215, 1]; // 23:56
const MIDNIGHT: &[u8] = &[16, 40, 24, 215, 1]; // 00:00 (minute omitted)
const DAWN: &[u8] = &[8, 232, 2, 16, 47, 24, 215, 1]; // 06:00

#[derive(Clone, Copy)]
enum Case {
    Client,
    Cycle,
    NoCapability,
    MissingAtJoin,
    MissingDuringRefresh,
    Resume,
    Stale,
}

#[test]
fn w20a_join_and_refresh_publish_exact_dusk_midnight_and_dawn_bytes() -> TestResult {
    run_case(
        Case::Cycle,
        "w20a_join_and_refresh_publish_exact_dusk_midnight_and_dawn_bytes",
    )
}

#[test]
fn w20a_peer_without_light_capability_receives_no_domain_18() -> TestResult {
    run_case(
        Case::NoCapability,
        "w20a_peer_without_light_capability_receives_no_domain_18",
    )
}

#[test]
fn w20a_unavailable_join_clock_disconnects_before_any_snapshot() -> TestResult {
    run_case(
        Case::MissingAtJoin,
        "w20a_unavailable_join_clock_disconnects_before_any_snapshot",
    )
}

#[test]
fn w20a_unavailable_refresh_clock_disconnects_without_a_light_delta() -> TestResult {
    run_case(
        Case::MissingDuringRefresh,
        "w20a_unavailable_refresh_clock_disconnects_without_a_light_delta",
    )
}

#[test]
fn w20a_lost_dusk_delta_resumes_with_current_dawn_snapshot_at_carried_revision() -> TestResult {
    run_case(
        Case::Resume,
        "w20a_lost_dusk_delta_resumes_with_current_dawn_snapshot_at_carried_revision",
    )
}

#[test]
fn w20a_replaced_transport_cannot_publish_another_light_snapshot() -> TestResult {
    run_case(
        Case::Stale,
        "w20a_replaced_transport_cannot_publish_another_light_snapshot",
    )
}

// Inject the UTC fact while keeping the composed admission and its generation fence.
struct ClockInput<'o, 'a, 'f, 's> {
    owner: &'o ComposedFreshAdmission<'a, 'f, 's>,
    minute: Cell<Option<u64>>,
}

impl FreshAdmissionAuthority for ClockInput<'_, '_, '_, '_> {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.owner.admit(attempt).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        self.owner.observe_visible_entities(actor).await
    }

    async fn join_snapshot_fence(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<JoinSnapshotFence> {
        self.owner.join_snapshot_fence(actor, admitted).await
    }

    fn test_durability_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        Some(self.owner.root)
    }

    fn world_clock_utc_ms(&self) -> Option<u64> {
        self.minute.get().map(|minute| minute * 2_500)
    }
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case, name).map_err(|error| error.to_string()))?
        .join();
    match result {
        Ok(result) => result.map_err(Into::into),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

struct FreshIds;

impl ConnectionIdentifiers for FreshIds {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

fn scenario(case: Case, name: &str) -> TestResult {
    run(async |admin| {
        let fresh = !matches!(case, Case::Resume | Case::Stale);
        let h = Harness::create_with_admission_seed(admin, "f_w20a_daylight", fresh, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        let request = prepare_owned_session_request(&h).await?;
        let binding = request.binding();
        let store = FreshAdmissionStore::from_root(h.root.clone());
        if fresh {
            store
                .release_logout_session(
                    binding.candidate_session,
                    &binding.account_id,
                    binding.transport,
                )
                .await?;
        }
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        let selected = if matches!(case, Case::NoCapability) {
            SPATIAL
        } else {
            LIGHT
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let admitted = if fresh {
            let token = RecoverySource::fresh_token(91)?;
            let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
                schema_revision: 1,
                character_id: binding.initial_commit().map_err(debug)?.character_id(),
                admission_material: token.as_bytes(),
                client_build_id: "w20a-daylight",
                supported_capabilities: selected,
            })?;
            let admitted = Box::pin(admit_frame(&mut server, &bootstrap, &owner, &FreshIds))
                .await
                .map_err(debug)?;
            let frame = tokio::time::timeout(
                Duration::from_secs(5),
                FrameReader::default().next(&mut client),
            )
            .await??;
            let frame = decode_wire_envelope(&frame).map_err(debug)?;
            assert_eq!(frame.message_type(), MessageType::ServerAccepted);
            let accepted = decode_server_accepted(frame.payload()).map_err(debug)?;
            assert_eq!(accepted.game_session_id, admitted.game_session_id);
            assert_eq!(accepted.selected_capabilities, selected);
            // Read the committed row through the fixture pool. The node's
            // optional admission follow-ups may still hold the gameplay pass.
            let active: bool = sqlx::query_scalar(
                "SELECT session_state = 2 FROM game_durability_reconnect_sessions
                 WHERE game_session_id = encode($1, 'hex')::uuid",
            )
            .bind(admitted.game_session_id.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert!(
                active,
                "ServerAccepted must follow the durable active session"
            );
            admitted
        } else {
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(
                store.current_session(admitted.game_session_id).await?,
            );
            owner.states.command_ingress.admit(admitted.game_session_id);
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), selected)
                    .ok_or("light selection")?;
            admitted
        };
        let clock = ClockInput {
            owner: &owner,
            minute: Cell::new((!matches!(case, Case::MissingAtJoin)).then_some(1046)),
        };

        if matches!(case, Case::Client) {
            let result = client_e2e::exercise(&h, admitted, &clock).await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        let clock_ref = &clock;
        let peer = async move {
            let mut reader = FrameReader::default();
            if matches!(case, Case::MissingAtJoin) {
                return expect_join_refusal(&mut reader, &mut client).await;
            }
            let initial = if matches!(case, Case::NoCapability) {
                None
            } else {
                Some((0, DAY))
            };
            snapshot(&mut reader, &mut client, 1, initial).await?;
            clock_ref.minute.set(Some(1050));
            match case {
                Case::Cycle => {
                    delta(&mut reader, &mut client, 0, DUSK).await?;
                    clock_ref.minute.set(Some(1436));
                    delta(&mut reader, &mut client, 1, NIGHT).await?;
                    // Advance at least four minutes in UTC across midnight to meet the pacer.
                    clock_ref.minute.set(Some(1440));
                    delta(&mut reader, &mut client, 2, MIDNIGHT).await?;
                    clock_ref.minute.set(Some(1800));
                    delta(&mut reader, &mut client, 3, DAWN).await?;
                    until_probe_without_light(&mut reader, &mut client).await?;
                }
                Case::NoCapability => {
                    until_probe_without_light(&mut reader, &mut client).await?;
                }
                Case::MissingDuringRefresh => {
                    clock_ref.minute.set(None);
                    return expect_disconnect_without_light(&mut client).await;
                }
                Case::Resume | Case::Stale => {
                    // The observer witnesses the outbound dusk frame, but the old peer never
                    // acknowledges or applies its sequence. Resume uses its pre-dusk cursor.
                    delta(&mut reader, &mut client, 0, DUSK).await?;
                }
                Case::Client => return Err("client clock handled above".into()),
                Case::MissingAtJoin => unreachable!(),
            }
            Ok(())
        };
        let (end, peer) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(serve(server, admitted, &clock), peer)
        })
        .await?;
        peer?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("unexpected serve termination: {end:?}").into());
        };
        let revision = match case {
            Case::Cycle => 4,
            Case::Resume | Case::Stale => 1,
            _ => 0,
        };
        assert_eq!(ended.continuity.world_clock_revision, revision);
        if matches!(case, Case::Resume | Case::Stale) {
            assert_eq!(
                owner.lose_control(ended, Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            assert_eq!(
                store
                    .current_session(ended.game_session_id)
                    .await?
                    .session_state(),
                crate::foundation::GameSessionState::Reconnectable,
            );
            clock.minute.set(Some(1800));
            let token = RecoverySource::token(2)?;
            // The fixture sends ClientResume with last_applied_server_sequence zero.
            assert_eq!(admitted.continuity.server_sequence, 0);
            let resumed =
                resume_same_session(&owner, admitted.game_session_id, &token, 2, LIGHT).await?;
            assert_eq!(resumed.game_session_id, admitted.game_session_id);
            assert_eq!(resumed.continuity.connection_generation, 2);
            let durable = store.current_session(resumed.game_session_id).await?;
            assert_eq!(
                durable.session_state(),
                crate::foundation::GameSessionState::Active
            );
            assert_eq!(
                durable.current_transport(),
                resumed.controller.map(|binding| binding.transport)
            );
            assert_eq!(resumed.continuity.world_clock_revision, 1);
            let stale = matches!(case, Case::Stale);
            let (server, mut client) = tokio::io::duplex(1 << 20);
            let peer = async move {
                let mut reader = FrameReader::default();
                if stale {
                    return expect_join_refusal(&mut reader, &mut client).await;
                }
                snapshot(&mut reader, &mut client, 2, Some((1, DAWN))).await?;
                until_probe_without_light(&mut reader, &mut client).await
            };
            let (end, peer) = tokio::time::timeout(Duration::from_secs(20), async {
                tokio::join!(
                    serve(server, if stale { ended } else { resumed }, &clock),
                    peer
                )
            })
            .await?;
            peer?;
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        }
        drop(owner);
        drop(seal);
        h.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn serve(
    mut stream: DuplexStream,
    admitted: AdmittedSession,
    clock: &ClockInput<'_, '_, '_, '_>,
) -> ConnectionEnd {
    serve_admitted(&mut stream, admitted, clock, IDLE_LIVENESS).await
}

async fn snapshot(
    reader: &mut FrameReader,
    client: &mut DuplexStream,
    generation: u64,
    expected: Option<(u64, &[u8])>,
) -> TestResult {
    let mut actual = Vec::new();
    loop {
        let bytes = reader.next(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.connection_generation(), generation);
        match frame.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                for domain in domains.into_iter().filter(|domain| domain.domain_id == 18) {
                    assert_eq!(domain.snapshot_type, 1);
                    actual.push((domain.revision, domain.payload.to_vec()));
                }
            }
            MessageType::SnapshotCommit => break,
            MessageType::StateDelta => return Err("delta before snapshot commit".into()),
            _ => {}
        }
    }
    assert_eq!(
        actual,
        expected
            .into_iter()
            .map(|(rev, bytes)| (rev, bytes.to_vec()))
            .collect::<Vec<_>>()
    );
    Ok(())
}

async fn delta(
    reader: &mut FrameReader,
    client: &mut DuplexStream,
    from: u64,
    expected: &[u8],
) -> TestResult {
    loop {
        let bytes = reader.next(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(frame.payload()).map_err(debug)?;
            if delta.domain_id == 18 {
                assert_eq!(delta.base_revision, from);
                assert_eq!(delta.new_revision, from + 1);
                assert_eq!(delta.delta_type, 1);
                assert_eq!(delta.payload, expected);
                return Ok(());
            }
        }
    }
}

async fn expect_disconnect_without_light(client: &mut DuplexStream) -> TestResult {
    let mut trailing = [0];
    assert_eq!(
        client.read(&mut trailing).await?,
        0,
        "expected EOF, received a trailing byte: {trailing:?}",
    );
    Ok(())
}

async fn expect_join_refusal(reader: &mut FrameReader, client: &mut DuplexStream) -> TestResult {
    let bytes = reader.next(client).await?;
    let frame = decode_wire_envelope(&bytes).map_err(debug)?;
    assert_eq!(frame.message_type(), MessageType::ProtocolError);
    let error = oteryn_protocol_oteryn::decode_protocol_error(frame.payload()).map_err(debug)?;
    assert_eq!(error.error_code, 1051);
    expect_disconnect_without_light(client).await
}

// A liveness probe is later than the visibility refresh. Hold the UTC fact
// fixed through that refresh so a replay or same-instant delta is observable.
async fn until_probe_without_light(
    reader: &mut FrameReader,
    client: &mut DuplexStream,
) -> TestResult {
    loop {
        let bytes = reader.next(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        match frame.message_type() {
            MessageType::LivenessProbe => return Ok(()),
            MessageType::StateDelta => {
                let delta = decode_state_delta(frame.payload()).map_err(debug)?;
                assert_ne!(
                    delta.domain_id, 18,
                    "unexpected replay or unnegotiated clock delta"
                );
            }
            _ => {}
        }
    }
}
