//! A long holder read defers only an established observer's staged presentation.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::cosmetics_fixture::{
    activated_with_optional_cosmetics, cosmetics_test_packet,
};
use crate::foundation::{
    CharacterLease, ExactActorRef, GameSessionId, MessageType, decode_wire_envelope,
};
use crate::gameplay_transport::appearance_change::observation::{Observation, ObservationError};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, IDLE_LIVENESS, LivenessPolicy, serve_admitted, with_connection_trace,
};
use crate::gameplay_transport::item_view::InventoryItems;
use crate::gameplay_transport::world_spatial::{
    ChannelEntities, ChannelEntity, VisibleKind, WorldSpatialObservation,
};
use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, ComposedFreshAdmission, item_fence_of};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::world_clock::STATE_DOMAIN_WORLD_CLOCK;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection,
    StepDisposition, decode_step_result, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityFields, decode_world_spatial_entities_delta_with_fields,
};
use oteryn_protocol_oteryn::{appearance, decode_state_delta};
use std::cell::Cell;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::Notify;

#[derive(Clone, Copy)]
enum Case {
    Busy,
    JoinBusy,
    JoinBusyThenFree,
    JoinAfterHolderDeadline,
    JoinRefused,
    PartialSnapshot,
    FirstRefreshDeadline,
    Storage,
    SlowRead,
    Authority,
    ObjectLook { pinned: bool },
}

const TRACE: [u8; 16] = [0x81; 16];

#[test]
fn appearance_periodic_holder_busy_postgres_keeps_live_peer_and_discards_staged_cursors()
-> TestResult {
    run_case(Case::Busy)
}

#[test]
fn busy_holder_enrichment_degrades_postgres() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    run_case(Case::JoinBusy)
}

#[test]
fn join_appearance_waits_for_busy_holder_and_completes_without_1051_postgres() -> TestResult {
    run_case(Case::JoinBusyThenFree)
}

#[test]
fn join_appearance_idle_read_survives_the_holder_wait_deadline_postgres() -> TestResult {
    run_case(Case::JoinAfterHolderDeadline)
}

#[test]
fn busy_holder_join_closes_with_one_error_or_a_partial_snapshot_postgres() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(Case::JoinRefused)?;
    run_case(Case::PartialSnapshot)
}

#[test]
fn appearance_first_live_refresh_deadline_postgres_keeps_serving_and_recovers() -> TestResult {
    run_case(Case::FirstRefreshDeadline)
}

#[test]
fn appearance_periodic_storage_failure_postgres_still_disconnects() -> TestResult {
    run_case(Case::Storage)
}

#[test]
fn appearance_periodic_slow_read_postgres_keeps_serving() -> TestResult {
    run_case(Case::SlowRead)
}

#[test]
fn appearance_periodic_authority_failure_postgres_still_disconnects() -> TestResult {
    run_case(Case::Authority)
}

#[test]
fn appearance_periodic_unpinned_object_look_postgres_keeps_serving() -> TestResult {
    run_case(Case::ObjectLook { pinned: false })
}

#[test]
fn appearance_periodic_pinned_object_look_postgres_needs_no_item_policy() -> TestResult {
    run_case(Case::ObjectLook { pinned: true })
}

fn run_case(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "periodic appearance test thread panicked")??;
    Ok(())
}

// The real appearance owner and holder are exercised through serve_admitted.
// Other projections are fixed fixture observations so contention in a different
// periodic owner cannot decide whether the appearance boundary was reached.
struct ProjectionOwner<'o, 'a, 'f, 's> {
    owner: &'o ComposedFreshAdmission<'a, 'f, 's>,
    baseline: WorldSpatialObservation,
    channel: ChannelEntities,
    live_visibility: Cell<bool>,
    object_look_skipped: Cell<bool>,
    clock_ms: Cell<u64>,
    item_offset: Cell<i32>,
    arm: Cell<bool>,
    expire_pass: Cell<bool>,
    /// The join reads the same boundary; this case holds the first live refresh instead.
    live_only: bool,
    entered: Notify,
    resume: Notify,
    busy: Cell<u32>,
    unavailable: Cell<u32>,
    /// Reads that the join window ended before they answered.
    cut: Cell<u32>,
    refuse_initial: bool,
}

impl FreshAdmissionAuthority for ProjectionOwner<'_, '_, '_, '_> {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(self.baseline)
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        if self.live_visibility.get() {
            return self.owner.observe_visible_entities(actor).await;
        }
        let mut channel = self.channel.clone();
        let offset = self.item_offset.get();
        if offset != 0 {
            let mut position = self.baseline.actor_position;
            position.x += offset;
            channel.entities.push(ChannelEntity {
                source_icons: Default::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: oteryn_protocol_oteryn::world_spatial::StepDirection::South,
                kind: VisibleKind::GroundItem {
                    item_definition_ref: std::num::NonZeroU32::new(1)?,
                },
                identity: id(120),
                // Ground items carry no actor incarnation on the wire.
                generation: 0,
                position,
                revision: u64::try_from(offset).ok()?,
            });
        }
        Some(channel)
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        Some(InventoryItems::default())
    }

    fn world_clock_utc_ms(&self) -> Option<u64> {
        Some(self.clock_ms.get())
    }

    fn deferred_appearance(&self, empty_outfit: bool, entities: &[appearance::EntityRef]) -> Option<Observation> {
        self.owner.deferred_appearance(empty_outfit, entities)
    }

    async fn appearance_observation_projected(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        empty_outfit: bool,
        entities: Vec<appearance::EntityRef>,
    ) -> Option<Observation> {
        self.owner
            .appearance_observation_projected(actor, session, empty_outfit, entities)
            .await
    }

    async fn appearance_observation_projected_result(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        empty_outfit: bool,
        entities: Vec<appearance::EntityRef>,
        periodic: bool,
    ) -> Result<Observation, ObservationError> {
        if self.refuse_initial {
            return Err(ObservationError::Unavailable);
        }
        let hold = periodic || !self.live_only;
        if hold && self.arm.replace(false) {
            self.entered.notify_one();
            self.resume.notified().await;
        }
        self.cut.set(self.cut.get() + 1);
        let observation = self
            .owner
            .appearance_observation_projected_result(actor, session, empty_outfit, entities, periodic);
        let result = if hold && self.expire_pass.replace(false) {
            tokio::time::pause();
            let mut observation = std::pin::pin!(observation);
            let first =
                std::future::poll_fn(|cx| std::task::Poll::Ready(observation.as_mut().poll(cx)))
                    .await;
            assert!(first.is_pending(), "the fenced read should be in flight");
            // Advance the Rust deadline while PostgreSQL's clock stays real.
            tokio::time::advance(crate::durability::DB_PASS_DEADLINE).await;
            tokio::time::resume();
            observation.await
        } else {
            observation.await
        };
        self.cut.set(self.cut.get() - 1);
        match &result {
            Err(ObservationError::HolderBusy) => {
                self.busy.set(self.busy.get() + 1);
                // Change the source before another refresh can stage it, so
                // reusing the originally rejected offset 1 still fails below.
                self.item_offset.set(2);
            }
            Err(
                ObservationError::Unavailable
                | ObservationError::SlowReads
                | ObservationError::Changed { .. }
                | ObservationError::RespawnPending,
            ) => self.unavailable.set(self.unavailable.get() + 1),
            Ok(observation) => {
                if !observation.skipped.is_empty() {
                    self.object_look_skipped.set(true);
                }
            }
        }
        result
    }
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let tag = match case {
            Case::Busy => "appearance_periodic_busy",
            Case::JoinBusy => "appearance_join_busy",
            Case::JoinBusyThenFree => "appearance_join_busy_then_free",
            Case::JoinAfterHolderDeadline => "appearance_join_after_holder_deadline",
            Case::JoinRefused => "appearance_join_refused",
            Case::PartialSnapshot => "appearance_partial_snapshot",
            Case::FirstRefreshDeadline => "appearance_first_refresh_deadline",
            Case::Storage => "appearance_periodic_storage",
            Case::SlowRead => "appearance_periodic_slow_read",
            Case::Authority => "appearance_periodic_authority",
            Case::ObjectLook { pinned: false } => "appearance_periodic_unpinned_object_look",
            Case::ObjectLook { pinned: true } => "appearance_periodic_pinned_object_look",
        };
        let h = Harness::create_appearance(admin, tag).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let (controller, pin) =
            activated_with_optional_cosmetics(world, None, Some(&serde_json::to_vec(&packet)?));
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        let offered = crate::gameplay_transport::appearance_change::offer::offered(
            owner.offered_capabilities(),
            owner.appearance_available(),
        );
        let mut selected = vec![4, 6, 19, 25];
        if matches!(case, Case::ObjectLook { .. }) {
            selected.push(appearance::CAPABILITY_FORGE_CREATURE_V1);
        }
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &selected).ok_or("appearance capabilities")?;
        let projection = ProjectionOwner {
            owner: &owner,
            baseline: owner.observe(actor).await.ok_or("baseline")?,
            channel: owner
                .observe_visible_entities(actor)
                .await
                .ok_or("channel")?,
            live_visibility: Cell::new(false),
            object_look_skipped: Cell::new(false),
            clock_ms: Cell::new(0),
            item_offset: Cell::new(0),
            arm: Cell::new(matches!(case, Case::FirstRefreshDeadline)),
            expire_pass: Cell::new(matches!(case, Case::FirstRefreshDeadline)),
            live_only: matches!(case, Case::FirstRefreshDeadline),
            entered: Notify::new(),
            resume: Notify::new(),
            busy: Cell::new(0),
            unavailable: Cell::new(0),
            cut: Cell::new(0),
            refuse_initial: matches!(case, Case::JoinRefused),
        };
        assert_eq!(projection.channel.entities.len(), 1);

        if matches!(case, Case::JoinRefused | Case::PartialSnapshot) {
            let partial = matches!(case, Case::PartialSnapshot);
            // Give the first snapshot write exactly enough credit for a partial
            // prefix. Withhold peer reads until the join's peer-write budget expires.
            let (mut server, mut client) = tokio::io::duplex(if partial { 2 } else { 4096 });
            let join_window = std::time::Duration::from_secs(1);
            let deadline = tokio::time::Instant::now() + join_window;
            let liveness = LivenessPolicy {
                interval: join_window / 2,
                missed_limit: 1,
            };
            let end = tokio::time::timeout_at(
                deadline + std::time::Duration::from_millis(250),
                crate::gameplay_transport::connection::serve_admitted_by(
                    &mut server, admitted, &projection, liveness, Some(deadline),
                ),
            ).await?;
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
            drop(server);
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).await?;
            if partial {
                assert_eq!(bytes, [0, 0], "only the partial snapshot prefix reached the peer");
            } else {
                let (prefix, frame) = bytes.split_first_chunk::<4>().ok_or("missing E1051 frame")?;
                assert_eq!(usize::try_from(u32::from_be_bytes(*prefix))?, frame.len());
                let envelope = decode_wire_envelope(frame).map_err(debug)?;
                assert_eq!(envelope.message_type(), MessageType::ProtocolError);
                assert_eq!(envelope.connection_generation(), admitted.continuity.connection_generation);
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload()).map_err(debug)?;
                assert_eq!(error.error_code, 1051, "one complete E1051 with zero trailing bytes");
            }
            drop(projection);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        if matches!(case, Case::JoinBusyThenFree | Case::JoinAfterHolderDeadline) {
            let initial = projection.appearance_observation_projected_result(
                actor, session, false,
                vec![appearance::EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                }],
                false,
            ).await.map_err(debug)?;
            assert!(!initial.catalogue.outfits.is_empty());
            let (held, deadline) = if matches!(case, Case::JoinAfterHolderDeadline) {
                projection.arm.set(true);
                (None, tokio::time::Instant::now() + std::time::Duration::from_secs(1))
            } else {
                let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())?;
                (Some(held), tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW)
            };
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                let end = crate::gameplay_transport::connection::serve_admitted_by(
                    &mut server, admitted, &projection, IDLE_LIVENESS, Some(deadline),
                ).await;
                drop(server);
                end
            };
            let reading = async {
                let appearance = read_snapshot(&mut client).await?;
                assert_eq!(appearance.bindings.len(), 1);
                assert_eq!(appearance.catalogue, initial.catalogue, "join received the durable appearance");
                client.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let release = async {
                if let Some(mut held) = held {
                    while !owner.root.has_holder_waiter() {
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                    held.return_to_pool_observed_until(
                        std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
                    ).await;
                } else {
                    projection.entered.notified().await;
                    tokio::time::sleep_until(deadline).await;
                    projection.resume.notify_one();
                }
            };
            let (end, result, ()) = tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, async {
                tokio::join!(serving, reading, release)
            }).await?;
            result?;
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
            drop(projection);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        if matches!(case, Case::JoinBusy) {
            let mut held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())?;
            let _ = owner.chat_open(session).await;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
                let end = crate::gameplay_transport::connection::serve_admitted_by(
                    &mut server, admitted, &projection, IDLE_LIVENESS, Some(deadline),
                ).await;
                drop(server);
                end
            };
            let reading = async {
                let appearance = read_snapshot(&mut client).await?;
                assert_eq!(appearance.bindings.len(), 1);
                assert_eq!(appearance.catalogue.selected, None);
                assert_eq!(projection.busy.get() + projection.cut.get(), 1, "join used the real busy appearance boundary");
                client.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (end, result) = tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, async {
                tokio::join!(serving, reading)
            }).await?;
            result?;
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
            held.return_to_pool_observed_until(std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE).await;
            drop(projection);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = with_connection_trace(
                TRACE,
                serve_admitted(&mut server, admitted, &projection, IDLE_LIVENESS),
            )
            .await;
            drop(server);
            end
        };
        let (peer_projection, peer_owner, peer_harness) = (&projection, &owner, &h);
        let peer = async move {
            let (projection, owner, h) = (peer_projection, peer_owner, peer_harness);
            let initial = read_snapshot(&mut client).await?;
            let binding = initial.bindings.first().ok_or("initial binding")?;
            assert_eq!(initial.bindings.len(), 1);
            assert_eq!(initial.high_water, 1);
            assert_eq!(binding.appearance_ref, 1);
            if let Case::ObjectLook { pinned } = case {
                observe_object_look(&mut client, projection, actor, pinned).await?;
                client.shutdown().await?;
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            let mut probes = 0;
            if matches!(case, Case::Busy) {
                // Begin the contention window with a real live peer's ACK ready.
                loop {
                    let bytes = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                    if envelope.message_type() == MessageType::LivenessProbe {
                        projection.item_offset.set(1);
                        projection.arm.set(true);
                        acknowledge(&mut client, envelope.payload(), 0).await?;
                        probes += 1;
                        break;
                    }
                    assert_ne!(envelope.message_type(), MessageType::StateDelta);
                }
            } else if !matches!(case, Case::FirstRefreshDeadline) {
                projection.arm.set(true);
            }
            projection.entered.notified().await;
            assert!(owner.runtime.try_lock().is_ok());
            assert!(owner.states.spell_states.try_lock().is_ok());
            match case {
                Case::JoinBusy | Case::JoinBusyThenFree | Case::JoinAfterHolderDeadline | Case::JoinRefused | Case::PartialSnapshot => return Err("join case reached live cadence".into()),
                Case::Busy => {
                    let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()).map_err(debug)?;
                    let held_at = tokio::time::Instant::now();
                    install_temporary(owner, actor, session).await?;
                    projection.clock_ms.set(150_000);
                    projection.resume.notify_one();
                    let mut sequence = 0;
                    // A due independent clock frame must be emitted while the real
                    // holder is still occupied; no staged mapping/spatial frame may be.
                    loop {
                        let bytes = read_frame(&mut client).await?;
                        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                        if envelope.message_type() == MessageType::LivenessProbe {
                            acknowledge(&mut client, envelope.payload(), sequence).await?;
                            probes += 1;
                            continue;
                        }
                        assert_eq!(envelope.message_type(), MessageType::StateDelta);
                        sequence += 1;
                        assert_eq!(envelope.server_sequence(), sequence);
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        assert_eq!(delta.domain_id, 18, "staged projection escaped while Busy");
                        assert!(
                            projection.busy.get() > 0,
                            "clock bypassed the busy appearance read"
                        );
                        break;
                    }
                    // This is the contract being exercised, not a readiness sleep:
                    // retain the holder beyond the entire existing command window.
                    tokio::time::sleep_until(
                        held_at + COMMAND_HOLDER_WINDOW + std::time::Duration::from_millis(100),
                    )
                    .await;
                    assert!(held_at.elapsed() > COMMAND_HOLDER_WINDOW);
                    assert!(owner.runtime.try_lock().is_ok());
                    assert!(owner.states.spell_states.try_lock().is_ok());
                    // The previously staged position must also be discarded.
                    assert_eq!(projection.item_offset.get(), 2);
                    expect_rejected_step(&mut client, sequence).await?;
                    // The command result takes the next server sequence.
                    sequence += 1;
                    drop(held);
                    let mut mapped = false;
                    let mut spatial = false;
                    while !spatial || probes < 2 {
                        let bytes = read_frame(&mut client).await?;
                        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                        if envelope.message_type() == MessageType::LivenessProbe {
                            acknowledge(&mut client, envelope.payload(), sequence).await?;
                            probes += 1;
                            continue;
                        }
                        assert_eq!(envelope.message_type(), MessageType::StateDelta);
                        sequence += 1;
                        assert_eq!(envelope.server_sequence(), sequence);
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        assert_eq!((delta.base_revision, delta.new_revision), (1, 2));
                        match delta.domain_id {
                            21 => {
                                assert!(!mapped && !spatial);
                                let update =
                                    appearance::Mappings::decode(delta.payload).map_err(debug)?;
                                assert_eq!(update.upserts.len(), 1);
                                assert!(update.forgets.is_empty());
                                assert_eq!(
                                    update.upserts[0].appearance_ref,
                                    binding.appearance_ref
                                );
                                assert!(matches!(
                                    update.upserts[0].look,
                                    appearance::Look::Outfit {
                                        look_type: 1593,
                                        ..
                                    }
                                ));
                                mapped = true;
                            }
                            1 => {
                                assert!(mapped && !spatial);
                                let (update, _) = decode_world_spatial_entities_delta_with_fields(
                                    delta.payload,
                                    EntityFields::selected(
                                        admitted.continuity.selected_capabilities.as_slice(),
                                    ),
                                )
                                .map_err(debug)?;
                                assert_eq!(update.enter.len(), 1);
                                assert_eq!(update.update.len(), 1);
                                assert!(update.leave.is_empty());
                                assert_eq!(
                                    update.enter[0].position.x,
                                    projection.baseline.actor_position.x + 2
                                );
                                let oteryn_protocol_oteryn::world_spatial_entities::EntityDetail::Object { item_handle: Some(handle), .. } = update.enter[0].detail else {
                                    return Err("new ground item has no handle".into());
                                };
                                assert_eq!(
                                    handle.get(),
                                    1,
                                    "deferred candidate consumed an item handle"
                                );
                                spatial = true;
                            }
                            _ => return Err("unexpected projection domain".into()),
                        }
                    }
                    assert_eq!(sequence, 4);
                    assert_eq!(projection.unavailable.get(), 0);
                }
                Case::FirstRefreshDeadline => {
                    install_temporary(owner, actor, session).await?;
                    let mut locked = h.pool.begin().await?;
                    sqlx::query(
                        "LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE",
                    )
                    .execute(&mut *locked)
                    .await?;
                    // Queue a command while the first live observation is held at its
                    // barrier. Its result must arrive before releasing the blocked read.
                    send_step(&mut client).await?;
                    projection.resume.notify_one();
                    read_rejected_step(&mut client, 0).await?;
                    assert!(projection.busy.get() > 0);
                    locked.rollback().await?;
                    owner.root.await_ready().await?;

                    // The command result took the first server sequence.
                    read_recovered_projection(&mut client, binding, 1).await?;
                }
                Case::SlowRead => {
                    // One failed read keeps the last sent state; the next refresh sends the change.
                    install_temporary(owner, actor, session).await?;
                    hide_cosmetics(h, true).await?;
                    projection.resume.notify_one();
                    while projection.unavailable.get() == 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                    hide_cosmetics(h, false).await?;
                    projection.item_offset.set(2);
                    read_recovered_projection(&mut client, binding, 0).await?;
                }
                Case::Storage => {
                    // Every read fails at once: the session ends only at the limit of failed reads.
                    hide_cosmetics(h, true).await?;
                    projection.resume.notify_one();
                    loop {
                        let Ok(bytes) = read_frame(&mut client).await else {
                            break;
                        };
                        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                        assert_eq!(envelope.message_type(), MessageType::LivenessProbe);
                        acknowledge(&mut client, envelope.payload(), 0).await?;
                    }
                    hide_cosmetics(h, false).await?;
                }
                Case::Authority => {
                    owner.runtime.lock().await.retire_owner_cycle();
                    projection.resume.notify_one();
                    assert!(
                        read_frame(&mut client).await.is_err(),
                        "retired owner kept serving"
                    );
                }
                Case::ObjectLook { .. } => return Err("object look scenario was not run".into()),
            }
            client.shutdown().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, observed) = tokio::time::timeout(
            IDLE_LIVENESS.interval * 4,
            super::fixture::join_two(serving, peer),
        )
        .await?;
        observed?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("responsive appearance peer lost control: {end:?}").into());
        };
        match case {
            Case::JoinBusy | Case::JoinBusyThenFree | Case::JoinAfterHolderDeadline | Case::JoinRefused | Case::PartialSnapshot => return Err("join case reached live result".into()),
            Case::Busy => {
                assert_eq!(ended.continuity.server_sequence, 4);
                assert_eq!(ended.continuity.spatial_revision, 2);
                assert_eq!(ended.continuity.next_command_id, 2);
                assert!(projection.busy.get() > 0);
            }
            Case::FirstRefreshDeadline => {
                assert_eq!(ended.continuity.server_sequence, 3);
                assert_eq!(ended.continuity.spatial_revision, 2);
                assert_eq!(ended.continuity.next_command_id, 2);
                assert_eq!(projection.unavailable.get(), 0);
            }
            Case::SlowRead => {
                assert_eq!(ended.continuity.server_sequence, 2);
                assert_eq!(ended.continuity.spatial_revision, 2);
                assert_eq!(ended.continuity.next_command_id, 1);
            }
            Case::Storage => {
                assert_eq!(projection.unavailable.get(), 5);
                assert_eq!(ended.continuity.server_sequence, 0);
                assert_eq!(ended.continuity.spatial_revision, 1);
            }
            Case::Authority => {
                assert_eq!(projection.busy.get(), 0);
                assert_eq!(projection.unavailable.get(), 1);
                assert_eq!(ended.continuity.server_sequence, 0);
                assert_eq!(ended.continuity.spatial_revision, 1);
            }
            Case::ObjectLook { pinned } => {
                assert_eq!(ended.continuity.spatial_revision, if pinned { 2 } else { 1 });
                assert_eq!(ended.continuity.next_command_id, 2);
            }
        }
        drop(projection);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

/// A missing table refuses the periodic read at once, without a wait for its deadline.
async fn hide_cosmetics(h: &Harness, hidden: bool) -> TestResult {
    let rename = if hidden {
        "ALTER TABLE game_character_store_cosmetics RENAME TO hidden_store_cosmetics"
    } else {
        "ALTER TABLE hidden_store_cosmetics RENAME TO game_character_store_cosmetics"
    };
    sqlx::query(rename).execute(&h.pool).await?;
    Ok(())
}

/// Reads the changed appearance and then the changed surroundings.
async fn read_recovered_projection(
    client: &mut DuplexStream,
    binding: &appearance::Binding,
    mut sequence: u64,
) -> TestResult {
    let mut mapped = false;
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            acknowledge(client, envelope.payload(), sequence).await?;
            continue;
        }
        assert_eq!(envelope.message_type(), MessageType::StateDelta);
        sequence += 1;
        assert_eq!(envelope.server_sequence(), sequence);
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        assert_eq!((delta.base_revision, delta.new_revision), (1, 2));
        match delta.domain_id {
            appearance::STATE_DOMAIN_APPEARANCE => {
                assert!(!mapped);
                let update = appearance::Mappings::decode(delta.payload).map_err(debug)?;
                let [updated] = update.upserts.as_slice() else {
                    return Err("expected one recovered appearance".into());
                };
                assert_eq!(updated.entity, binding.entity);
                assert_eq!(updated.appearance_ref, binding.appearance_ref);
                assert!(matches!(
                    updated.look,
                    appearance::Look::Outfit {
                        look_type: 1593,
                        ..
                    }
                ));
                mapped = true;
            }
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                assert!(mapped);
                return Ok(());
            }
            _ => return Err("unexpected projection domain".into()),
        }
    }
}

async fn observe_object_look(
    client: &mut DuplexStream,
    projection: &ProjectionOwner<'_, '_, '_, '_>,
    actor: ExactActorRef,
    pinned: bool,
) -> TestResult {
    let native = projection
        .owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let creature_key = if pinned {
        "oteryn:creature.animated_sword"
    } else {
        "oteryn:creature.rootthing_cocoon"
    };
    let creature = {
        let mut runtime = projection.owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let here = runtime.read_actor_position(actor).map_err(debug)?.position();
        runtime
            .realize_native_qualification_spawn(
                pin,
                creature_key,
                crate::foundation::MovementLocalPosition {
                    x: here.x + 1,
                    ..here
                },
            )
            .map_err(debug)?
    };
    let source_id = creature.state.object_look_type.ok_or("object look source")?;
    assert!(native.item_policy_for_source_id(source_id).is_none());
    let index = native.item_index().ok_or("pinned Item index")?;
    let item_key = format!("oteryn:item.tibia.i{source_id}");
    let definition_ref = index
        .revision(&item_key)
        .and_then(|revision| index.definition_ref("Item", &item_key, revision));
    assert_eq!(definition_ref.is_some(), pinned);

    projection.live_visibility.set(true);
    projection.arm.set(true);
    projection.entered.notified().await;
    projection.clock_ms.set(150_000);
    projection.resume.notify_one();
    let mut sequence = 0;
    let mut mapped = false;
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            acknowledge(client, envelope.payload(), sequence).await?;
            continue;
        }
        assert_eq!(envelope.message_type(), MessageType::StateDelta);
        sequence += 1;
        assert_eq!(envelope.server_sequence(), sequence);
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        match delta.domain_id {
            appearance::STATE_DOMAIN_APPEARANCE if pinned => {
                let mapping = appearance::Mappings::decode(delta.payload).map_err(debug)?;
                let [binding] = mapping.upserts.as_slice() else {
                    return Err("expected one creature appearance".into());
                };
                assert_eq!(binding.entity.identity, creature.actor.placement_identity());
                assert_eq!(
                    binding.look,
                    appearance::Look::Item {
                        definition_ref: definition_ref.ok_or("pinned look")?.get(),
                    }
                );
                mapped = true;
            }
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY if pinned => assert!(mapped),
            STATE_DOMAIN_WORLD_CLOCK => break,
            _ => return Err("unexpected projection during object look refresh".into()),
        }
    }
    assert_eq!(sequence, if pinned { 3 } else { 1 });
    assert_eq!(mapped, pinned);
    assert_eq!(projection.object_look_skipped.get(), !pinned);
    expect_rejected_step(client, sequence).await
}

async fn expect_rejected_step(client: &mut DuplexStream, sequence: u64) -> TestResult {
    send_step(client).await?;
    read_rejected_step(client, sequence).await
}

async fn send_step(client: &mut DuplexStream) -> TestResult {
    super::autowalk_fixtures::send(
        client,
        1,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &encode_step_intent(StepDirection::North),
    )
    .await
}

async fn read_rejected_step(client: &mut DuplexStream, sequence: u64) -> TestResult {
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            acknowledge(client, envelope.payload(), sequence).await?;
            continue;
        }
        assert_eq!(envelope.message_type(), MessageType::CommandResult);
        let result =
            oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(result.command_id, 1);
        assert_eq!(result.status, oteryn_protocol_oteryn::CommandStatus::Rejected);
        assert_eq!(
            decode_step_result(result.payload).map_err(debug)?,
            StepDisposition::Rejected
        );
        return Ok(());
    }
}

async fn install_temporary(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    let member = owner
        .active_generation
        .ok_or("generation")?
        .native_gameplay()
        .ok_or("native")?
        .spell_appearances()
        .ok_or("appearances")?
        .for_look_type(1593)
        .ok_or("temporary outfit")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
    crate::spell::actor_conditions::apply_appearance(
        state,
        member.selection(),
        member.look_type(),
        600_000,
        owner.owner_now().get() / 1000,
    )
    .map_err(debug)?;
    state.advance_batch_revision().map_err(debug)?;
    Ok(())
}

async fn read_snapshot(client: &mut DuplexStream) -> TestResult<appearance::Snapshot> {
    let mut appearance = None;
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, body) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk_framing(envelope.payload())
                        .map_err(debug)?;
                for domain in oteryn_protocol_oteryn::decode_snapshot_body(body).map_err(debug)? {
                    if domain.domain_id == 21 {
                        appearance =
                            Some(appearance::Snapshot::decode(domain.payload).map_err(debug)?);
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return appearance.ok_or_else(|| "appearance snapshot missing".into());
            }
            MessageType::ProtocolError => {
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                    .map_err(debug)?;
                return Err(format!("join refused with protocol error {}", error.error_code).into());
            }
            _ => {}
        }
    }
}

async fn read_frame(client: &mut DuplexStream) -> TestResult<Vec<u8>> {
    let length = usize::try_from(client.read_u32().await?)?;
    if length > 1 << 20 {
        return Err("oversized test frame".into());
    }
    let mut bytes = vec![0; length];
    client.read_exact(&mut bytes).await?;
    Ok(bytes)
}

async fn acknowledge(client: &mut DuplexStream, payload: &[u8], sequence: u64) -> TestResult {
    let probe = oteryn_protocol_oteryn::decode_liveness_probe(payload).map_err(debug)?;
    let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe, sequence).map_err(debug)?;
    client.write_u32(u32::try_from(ack.len())?).await?;
    client.write_all(&ack).await?;
    Ok(())
}
