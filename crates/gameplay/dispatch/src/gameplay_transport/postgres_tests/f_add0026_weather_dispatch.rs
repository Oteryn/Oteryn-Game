use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::item_look_fixtures::read_frame;
use super::{Dependencies, TestResult, reset, track};
use crate::bestiary_postgres_harness::{configured_admin, runtime};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{AuthenticatedTransportRefV1, ExactActorRef};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
    FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, LivenessPolicy, ResumeAttempt,
    serve_admitted,
};
use crate::gameplay_transport::world_spatial::{ChannelEntities, WorldSpatialObservation};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use crate::world_weather::{WEATHER_SLOT_MS, WorldWeatherSource};
use oteryn_protocol_oteryn::world_weather::{
    DELTA_TYPE_WORLD_WEATHER_V1, SNAPSHOT_TYPE_WORLD_WEATHER_V1, STATE_DOMAIN_WORLD_WEATHER,
    WorldWeather, decode_world_weather,
};
use oteryn_protocol_oteryn::{self as wire, MessageType};
use std::{cell::Cell, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

const BEFORE: u64 = 12 * WEATHER_SLOT_MS - 1;
const AFTER: u64 = 12 * WEATHER_SLOT_MS;
const POLICY: LivenessPolicy = LivenessPolicy {
    interval: Duration::from_secs(1),
    ..IDLE_LIVENESS
};

// Keep the real runtime, shipped source, and durable generation check while
// controlling the UTC input independently of the PostgreSQL admission clock.
struct WeatherClock<'o, 'a, 'f, 's> {
    owner: &'o ComposedFreshAdmission<'a, 'f, 's>,
    utc_ms: Cell<u64>,
    sampled: tokio::sync::Notify,
}

impl FreshAdmissionAuthority for WeatherClock<'_, '_, '_, '_> {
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

    async fn staff_refresh(&self, admitted: AdmittedSession) -> bool {
        self.owner.staff_refresh(admitted).await
    }

    fn world_weather(&self) -> Option<&WorldWeatherSource> {
        self.owner.world_weather()
    }

    fn world_clock_utc_ms(&self) -> Option<u64> {
        self.sampled.notify_one();
        Some(self.utc_ms.get())
    }
}

#[derive(Default)]
struct WeatherFrames {
    snapshots: Vec<(u64, WorldWeather)>,
    deltas: Vec<(u64, u64, WorldWeather)>,
}

impl WeatherFrames {
    fn record(&mut self, frame: &[u8], generation: u64) -> TestResult {
        let envelope = wire::decode_wire_envelope(frame)?;
        assert_eq!(envelope.connection_generation(), generation);
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = wire::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_WORLD_WEATHER {
                        assert_eq!(domain.snapshot_type, SNAPSHOT_TYPE_WORLD_WEATHER_V1);
                        self.snapshots.push((
                            domain.revision,
                            decode_world_weather(domain.payload).map_err(debug)?,
                        ));
                    }
                }
            }
            MessageType::StateDelta => {
                let delta = wire::decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_WORLD_WEATHER {
                    assert_eq!(delta.delta_type, DELTA_TYPE_WORLD_WEATHER_V1);
                    self.deltas.push((
                        delta.base_revision,
                        delta.new_revision,
                        decode_world_weather(delta.payload).map_err(debug)?,
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn through(
        &mut self,
        client: &mut DuplexStream,
        generation: u64,
        until: MessageType,
    ) -> TestResult {
        loop {
            let frame = read_frame(client).await?;
            self.record(&frame, generation)?;
            if wire::decode_wire_envelope(&frame)?.message_type() == until {
                return Ok(());
            }
        }
    }

    async fn drain(&mut self, client: &mut DuplexStream, generation: u64) -> TestResult {
        let mut output = Vec::new();
        client.read_to_end(&mut output).await?;
        let mut cursor = output.as_slice();
        while !cursor.is_empty() {
            let length = u32::from_be_bytes(cursor[..4].try_into()?) as usize;
            self.record(&cursor[4..4 + length], generation)?;
            cursor = &cursor[4 + length..];
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Case {
    Duplicate,
    Reconnect,
    Superseded,
}

#[test]
fn duplicate_weather_refreshes_do_not_advance_the_revision() -> TestResult {
    run_case(
        Case::Duplicate,
        "duplicate_weather_refreshes_do_not_advance_the_revision",
    )
}

#[test]
fn reconnect_across_a_weather_period_sends_one_current_snapshot() -> TestResult {
    run_case(
        Case::Reconnect,
        "reconnect_across_a_weather_period_sends_one_current_snapshot",
    )
}

#[test]
fn superseded_weather_connection_emits_no_new_projection() -> TestResult {
    run_case(
        Case::Superseded,
        "superseded_weather_connection_emits_no_new_projection",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case, name).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "weather dispatch thread panicked")??;
    Ok(())
}

fn scenario(case: Case, name: &'static str) -> TestResult {
    let admin = configured_admin().ok_or("PostgreSQL admin route")?;
    let rt = runtime()?;
    let harness = rt.block_on(Harness::create_with_admission_seed(
        admin,
        "regional_weather",
        false,
        false,
    ))?;
    let exercise = async {
        let harness = &harness;
        reset();
        let recovery = RecoverySource::start(harness).await?;
        prepare_owned_session(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(harness, &authority);
        owner.evidence = &recovery.evidence;
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        track(&owner, &deps)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone())
                .current_session(admitted.game_session_id)
                .await?,
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 26])
                .ok_or("weather capabilities")?;
        admitted.continuity.world_weather_revision = 7;
        owner.states.command_ingress.admit(admitted.game_session_id);

        let position = owner
            .observe(deps.actor)
            .await
            .ok_or("actor position")?
            .actor_position;
        let source = owner.world_weather().ok_or("shipped weather source")?;
        let before = source.observe(position, BEFORE);
        let after = source.observe(position, AFTER);
        assert!(matches!(before, WorldWeather::Active { .. }));
        assert!(matches!(
            after,
            WorldWeather::Active {
                absolute_slot: 12,
                ..
            }
        ));
        assert_ne!(before, after);

        let clock = WeatherClock {
            owner: &owner,
            utc_ms: Cell::new(BEFORE),
            sampled: tokio::sync::Notify::new(),
        };
        let (mut server, client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = Box::pin(serve_admitted(&mut server, admitted, &clock, POLICY)).await;
            drop(server);
            end
        };
        let driving = async {
            let mut client = client;
            let mut frames = WeatherFrames::default();
            frames
                .through(&mut client, 1, MessageType::SnapshotCommit)
                .await?;
            assert_eq!(frames.snapshots, [(7, before)]);
            match case {
                Case::Duplicate => {
                    clock.utc_ms.set(AFTER);
                    while frames.deltas.is_empty() {
                        frames.record(&read_frame(&mut client).await?, 1)?;
                    }
                    assert_eq!(frames.deltas, [(7, 8, after)]);
                    // Consume the sample that produced the delta, then wait for a
                    // fresh weather observation at the tail of a later visibility refresh.
                    clock.sampled.notified().await;
                    clock.sampled.notified().await;
                    assert_eq!(frames.deltas, [(7, 8, after)]);
                }
                Case::Reconnect => {}
                Case::Superseded => {
                    let update = sqlx::query(
                        "UPDATE game_durability_reconnect_sessions SET current_generation=2
                             WHERE game_session_id=encode($1,'hex')::uuid AND current_generation=1",
                    )
                    .bind(admitted.game_session_id.as_bytes().as_slice())
                    .execute(&harness.pool)
                    .await?;
                    assert_eq!(update.rows_affected(), 1);
                    clock.utc_ms.set(AFTER);
                    // Keep input open so the serve loop itself has to fence the socket.
                    frames.drain(&mut client, 1).await?;
                    assert!(frames.deltas.is_empty(), "{:?}", frames.deltas);
                    return Ok::<_, Box<dyn std::error::Error>>(frames);
                }
            }
            client.shutdown().await?;
            frames.drain(&mut client, 1).await?;
            Ok(frames)
        };
        let (end, frames) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(serving, driving)
        })
        .await?;
        let frames = frames?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("unexpected connection end: {end:?}").into());
        };

        match case {
            Case::Duplicate => {
                assert_eq!(frames.deltas, [(7, 8, after)]);
                assert_eq!(ended.continuity.world_weather_revision, 8);
            }
            Case::Superseded => assert_eq!(ended.continuity.world_weather_revision, 7),
            Case::Reconnect => {
                assert!(frames.deltas.is_empty());
                assert_eq!(
                    owner.lose_control(ended, Duration::ZERO, None).await,
                    ControlLossResult::Recorded
                );
                clock.utc_ms.set(AFTER);
                let proof = RecoverySource::token(2)?;
                let resumed = owner
                    .resume(ResumeAttempt {
                        game_session_id: admitted.game_session_id,
                        recovery_material: proof.as_bytes(),
                        transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                        last_applied_server_sequence: admitted.continuity.server_sequence,
                        supported_capabilities: &[6, 26],
                    })
                    .await
                    .map_err(debug)?;
                assert_eq!(resumed.game_session_id, admitted.game_session_id);
                assert_eq!(resumed.continuity.connection_generation, 2);
                let (mut server, client) = tokio::io::duplex(1 << 20);
                let serving = async {
                    let end = Box::pin(serve_admitted(&mut server, resumed, &clock, POLICY)).await;
                    drop(server);
                    end
                };
                let driving = async {
                    let mut client = client;
                    let mut current = WeatherFrames::default();
                    current
                        .through(&mut client, 2, MessageType::SnapshotCommit)
                        .await?;
                    assert_eq!(
                        current.snapshots,
                        [(resumed.continuity.world_weather_revision, after)]
                    );
                    current
                        .through(&mut client, 2, MessageType::LivenessProbe)
                        .await?;
                    client.shutdown().await?;
                    current.drain(&mut client, 2).await?;
                    assert_eq!(
                        current.snapshots,
                        [(resumed.continuity.world_weather_revision, after)]
                    );
                    assert!(current.deltas.is_empty());
                    Ok::<_, Box<dyn std::error::Error>>(())
                };
                let (end, frames) = tokio::time::timeout(Duration::from_secs(10), async {
                    tokio::join!(serving, driving)
                })
                .await?;
                frames?;
                let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
                    return Err(format!("unexpected resumed connection end: {end:?}").into());
                };
                assert_eq!(
                    ended.continuity.world_weather_revision,
                    resumed.continuity.world_weather_revision
                );
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(exercise)));
    rt.block_on(harness.cleanup())?;
    result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
