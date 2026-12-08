//! Deadline regressions for browse retry while visibility refresh remains active.

use super::*;
use std::collections::VecDeque;
use tokio::io::AsyncWriteExt;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn browse_retry_waits_the_full_four_hundred_milliseconds_after_walk_completion() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::pause();
            let walk_finished = tokio::time::Instant::now();
            let mut deadline = WaitDeadline::new(walk_finished + WALK_USE_RETRY_DELAY);
            assert_eq!(deadline.due - walk_finished, Duration::from_millis(400));
            let mut wait = std::pin::pin!(deadline.next(std::future::pending::<()>()));
            tokio::time::advance(Duration::from_millis(399)).await;
            assert!(
                std::future::poll_fn(|context| std::task::Poll::Ready(
                    std::future::Future::poll(wait.as_mut(), context).is_pending(),
                ))
                .await
            );
            tokio::time::advance(Duration::from_millis(1)).await;
            assert_eq!(wait.await, None);
            // Tokio 1.53.1 rounds deadlines up to its next millisecond tick
            // (vendor/tokio-1.53.1/src/runtime/time/source.rs:17-20). The paused
            // executor may therefore wake one tick after the exact 400 ms due time.
            let elapsed = tokio::time::Instant::now() - walk_finished;
            assert!(elapsed >= Duration::from_millis(400));
            assert!(elapsed <= Duration::from_millis(400) + Duration::from_millis(1));
        });
    Ok(())
}

#[test]
fn browse_retry_deadline_progresses_after_a_slow_owner_refresh() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::pause();
            let due = tokio::time::Instant::now() + Duration::from_millis(400);
            let mut deadline = WaitDeadline::new(due);
            assert_eq!(
                deadline.next(std::future::ready("visibility")).await,
                Some("visibility")
            );
            // A healthy but slow database read can outlast both the 250 ms visibility cadence
            // and the retry delay. A newly ready visibility tick must not win again.
            tokio::time::advance(Duration::from_millis(600)).await;
            let calls = std::cell::Cell::new(0);
            let another_refresh = std::future::poll_fn(|_| {
                calls.set(calls.get() + 1);
                std::task::Poll::Ready("visibility")
            });
            assert_eq!(deadline.next(another_refresh).await, None);
            assert_eq!(calls.get(), 0);
        });
    Ok(())
}

#[test]
fn browse_retry_deadline_probe_prioritizes_held_input_without_waiting() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (mut server, mut client) = tokio::io::duplex(64);
            let mut frames = FrameReader::default();
            let mut held = VecDeque::from([(vec![1, 2], true, tokio::time::Instant::now())]);
            client.write_all(&[0, 0, 0, 3, 7, 8, 9]).await?;
            match ready_input(&mut server, &mut frames, &mut held, Some(0)).await {
                Some(poll::Next::Held(frame, behind_step, _)) => {
                    assert_eq!(frame, [1, 2]);
                    assert!(behind_step);
                }
                _ => return Err("held client input must keep priority".into()),
            }
            match ready_input(&mut server, &mut frames, &mut held, Some(0)).await {
                Some(poll::Next::Frame(frame)) => assert_eq!(frame?, [7, 8, 9]),
                _ => {
                    return Err(
                        "complete client frame must reach normal cancellation handling".into(),
                    );
                }
            }
            assert!(
                ready_input(&mut server, &mut frames, &mut held, Some(0))
                    .await
                    .is_none()
            );
            Ok(())
        })
}

#[test]
fn browse_retry_deadline_probe_retains_partial_frames_and_reports_disconnect() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (mut server, mut client) = tokio::io::duplex(64);
            let mut frames = FrameReader::default();
            let mut held = VecDeque::new();
            client.write_all(&[0, 0]).await?;
            assert!(
                ready_input(&mut server, &mut frames, &mut held, Some(0))
                    .await
                    .is_none()
            );
            client.write_all(&[0, 3, 7]).await?;
            assert!(
                ready_input(&mut server, &mut frames, &mut held, Some(0))
                    .await
                    .is_none()
            );
            client.write_all(&[8, 9]).await?;
            match ready_input(&mut server, &mut frames, &mut held, Some(0)).await {
                Some(poll::Next::Frame(frame)) => assert_eq!(frame?, [7, 8, 9]),
                _ => return Err("partial frame must remain buffered across the deadline".into()),
            }
            drop(client);
            assert!(matches!(
                ready_input(&mut server, &mut frames, &mut held, Some(0)).await,
                Some(poll::Next::Frame(Err(_)))
            ));
            Ok(())
        })
}

mod step_clock {
    use super::*;
    use crate::durability::DurabilityError;
    use crate::foundation::{ChannelRuntimeV1, MovementPositionSnapshot, NodeId};
    use crate::gameplay_transport::{
        AutoWalkRoute,
        attack::ChannelAttackStates,
        capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        item_move::{LoopMove, LoopMoveResult},
        item_view::ItemViewSnapshotDomain,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, browse_field, decode_command_result, encode_client_command,
        item_rotate, item_view, world_map, world_object, world_spatial,
    };
    use std::cell::{Cell, RefCell};
    use std::num::NonZeroU32;

    const SOURCE: ItemKey = ItemKey::Instance([2; 16]);
    const PACE: Duration = crate::gameplay_transport::COMMAND_HOLDER_WINDOW;

    struct Owner {
        position: MovementPositionSnapshot,
        busy: Cell<bool>,
        steps: Cell<usize>,
        step_started: tokio::sync::Notify,
        action_calls: Cell<usize>,
        idle_checks: Cell<usize>,
        closure_checks: Cell<usize>,
        step_timeout: Cell<bool>,
        clock: RefCell<ChannelAttackStates>,
    }

    impl Owner {
        fn record_action(&self) {
            self.action_calls.set(self.action_calls.get() + 1);
        }
    }

    impl FreshAdmissionAuthority for Owner {
        async fn account_closure_check(&self, _: AdmittedSession) -> bool {
            self.closure_checks.set(self.closure_checks.get() + 1);
            false
        }

        async fn gameplay_idle_exemptions(&self, _: AdmittedSession) -> Option<(bool, bool)> {
            self.idle_checks.set(self.idle_checks.get() + 1);
            Some((false, false))
        }

        async fn enter_input(
            &self,
            _: GameSessionId,
        ) -> Option<crate::gameplay_transport::input_gate::InputPermit<'_>> {
            if self.steps.get() == 1 && self.step_timeout.replace(false) {
                tokio::time::sleep(PACE * 2).await;
            }
            Some(crate::gameplay_transport::input_gate::InputPermit::ungated())
        }

        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            let position = self.position.position();
            Some(WorldSpatialObservation {
                content_generation: [7; 32],
                actor_position: world_spatial::ActorPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                },
            })
        }

        async fn activity_transfer_input(&self, _: AdmittedSession) -> Result<(), DurabilityError> {
            if self.busy.replace(false) {
                return Err(DurabilityError::HolderBusy(
                    crate::durability::HolderBusy::for_test(),
                ));
            }
            Ok(())
        }

        async fn observe_character_inventory(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<InventoryItems> {
            let item = |key| ViewItem {
                key,
                appearance_id: 0,
                item_definition_ref: NonZeroU32::MIN,
                count: NonZeroU32::MIN,
                sub_type: 0,
            };
            Some(InventoryItems {
                main_backpack: Some(item(ItemKey::Instance([1; 16]))),
                entries: vec![item(SOURCE)],
                equipment: Vec::new(),
            })
        }

        async fn observe_world_map(
            &self,
            actor: ExactActorRef,
            view: &mut SessionMapView,
            _: &mut SessionItemView,
        ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
            if view.revision() != 0 {
                return Some(Ok(None));
            }
            let observation = self.observe(actor).await?;
            let payload = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
                header: world_map::MapViewHeader {
                    content_generation: observation.content_generation,
                    bundle_digest: [8; 32],
                    reset_epoch: 0,
                    origin: observation.actor_position,
                    first_visible_floor: observation.actor_position.floor,
                },
                tiles: Vec::new(),
            })
            .ok()?;
            *view = SessionMapView::starting_after(1);
            Some(Ok(Some(MapUpdate::Snapshot(ItemViewSnapshotDomain {
                domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: 1,
                snapshot_type: 1,
                payload,
            }))))
        }

        async fn observe_character_equipment(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
            Some(Vec::new())
        }

        async fn move_loop_item(
            &self,
            _: ExactActorRef,
            _: UseCommand,
            _: LoopMove,
        ) -> LoopMoveResult {
            self.record_action();
            LoopMoveResult::TooFar
        }

        async fn observe_container(
            &self,
            _: ExactActorRef,
            _: Option<CurrentCharacterItemFence>,
            _: ItemKey,
        ) -> Option<ContainerObservation> {
            self.record_action();
            Some(ContainerObservation::TooFar)
        }

        async fn rotate_item(
            &self,
            _: AdmittedSession,
            _: u64,
            _: crate::gameplay_transport::item_rotate::Target,
            _: &[u8],
        ) -> Option<UseDisposition> {
            self.record_action();
            Some(UseDisposition::TooFar)
        }

        async fn use_event_world_object(
            &self,
            _: ExactActorRef,
            _: UseCommand,
            _: world_object::WorldObjectTarget,
        ) -> Result<Option<UseOutcome>, ()> {
            self.record_action();
            Ok(Some(UseOutcome {
                disposition: UseDisposition::TooFar,
                ..UseOutcome::rejected()
            }))
        }

        async fn item_walk_route(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            _: AutoWalkTarget,
        ) -> Result<Option<AutoWalkRoute>, ()> {
            Ok(Some(AutoWalkRoute {
                deferred: false,
                follow: None,
                expected: self.position,
                steps: [StepDirection::East, StepDirection::East].into(),
            }))
        }

        async fn item_walk_step(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            expected: MovementPositionSnapshot,
            _: StepDirection,
            _: Option<(ExactActorRef, MovementPositionSnapshot)>,
        ) -> (
            StepOutcome,
            Option<Duration>,
            Option<MovementPositionSnapshot>,
        ) {
            self.steps.set(self.steps.get() + 1);
            self.step_started.notify_one();
            (moved(), Some(PACE), Some(expected))
        }

        async fn item_walk_valid(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            expected: MovementPositionSnapshot,
        ) -> bool {
            expected == self.position
        }

        async fn begin_actor_step(
            &self,
            actor: ExactActorRef,
            holder: &std::sync::Arc<()>,
        ) -> Option<tokio::time::Instant> {
            self.clock
                .borrow_mut()
                .begin_step(actor, holder, tokio::time::Instant::now())
        }

        async fn record_actor_step_deadline(
            &self,
            actor: ExactActorRef,
            holder: &std::sync::Arc<()>,
            due: Option<tokio::time::Instant>,
        ) {
            self.clock.borrow_mut().record_step_deadline(
                actor,
                holder,
                tokio::time::Instant::now(),
                due,
            );
        }

        async fn paced_step(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            _: StepDirection,
        ) -> (StepOutcome, Option<Duration>) {
            (moved(), None)
        }
    }

    fn moved() -> StepOutcome {
        StepOutcome {
            disposition: StepDisposition::Moved,
            moved_to: None,
        }
    }

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    async fn issue(
        stream: &mut tokio::io::DuplexStream,
        owner: &Owner,
        session: &mut ServeState,
        next: poll::Next,
    ) -> TestResult {
        let input = inbound::receive(stream, owner, session, next)
            .await
            .map_err(|_| "movement command ingress")?
            .ok_or("movement command input")?;
        command::execute(stream, owner, session, input)
            .await
            .map_err(|_| "movement command execution")?;
        Ok(())
    }

    async fn command_result(
        client: &mut tokio::io::DuplexStream,
    ) -> Result<(u64, CommandStatus, Vec<u8>), Box<dyn std::error::Error>> {
        let mut frames = FrameReader::default();
        loop {
            let bytes = tokio::time::timeout(Duration::from_secs(2), frames.next(client)).await??;
            let envelope = decode_wire_envelope(&bytes)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload())?;
                return Ok((result.command_id, result.status, result.payload.to_vec()));
            }
        }
    }

    async fn walk_setup(
        command_type: u32,
        step_timeout: bool,
    ) -> Result<(Owner, ServeState, DuplexStream, DuplexStream, Vec<u8>), Box<dyn std::error::Error>>
    {
        let id = |tag| {
            let mut bytes = [tag; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes
        };
        let world_id = WorldId::decode(&id(1))?;
        let channel_id = ChannelId::decode(&id(2))?;
        let game_session_id = GameSessionId::decode(&id(3))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world_id,
            channel_id,
            NodeId::decode(&id(4))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            1,
            crate::content::channel_content_pin::ChannelContentPin::test(world_id),
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let position = runtime
            .borrow_movement_position()
            .read(actor)
            .map_err(debug)?;
        let owner = Owner {
            position,
            busy: Cell::new(true),
            steps: Cell::new(0),
            step_started: tokio::sync::Notify::new(),
            action_calls: Cell::new(0),
            idle_checks: Cell::new(0),
            closure_checks: Cell::new(0),
            step_timeout: Cell::new(step_timeout),
            clock: RefCell::default(),
        };
        let mut admitted = AdmittedSession {
            game_session_id,
            world_id,
            channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            item_fence: None,
            continuity: SessionContinuity {
                selected_capabilities: SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[
                        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                        CAPABILITY_WORLD_SPATIAL_ENTITIES,
                        CAPABILITY_WORLD_INTERACTION_V1,
                        CAPABILITY_ITEM_EQUIP_DROP_V1,
                        CAPABILITY_CONTAINER_TREE_V1,
                        CAPABILITY_ITEM_USE_V1,
                        world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                        browse_field::CAPABILITY_BROWSE_FIELD_V1,
                        item_rotate::CAPABILITY_ITEM_ROTATE_V1,
                    ],
                )
                .ok_or("movement capabilities")?,
                ..SessionContinuity::FRESH
            },
        };
        let (mut stream, client) = tokio::io::duplex(1 << 20);
        let session = setup::prepare(
            &mut stream,
            &mut admitted,
            &owner,
            IDLE_LIVENESS,
            actor,
            owner.observe(actor).await.ok_or("actor observation")?,
            integrity::Integrity::default(),
        )
        .await
        .map_err(|_| "movement setup")?;
        let handle = session
            .item_view
            .as_ref()
            .and_then(|items| items.table().handle(&SOURCE))
            .ok_or("source handle")?;
        let payload = match command_type {
            item_view::COMMAND_TYPE_ITEM_MOVE_INTENT => {
                item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
                    source: handle,
                    destination: item_view::ItemMoveDestination::MainBackpack,
                })
                .map_err(|error| format!("{error:?}"))?
            }
            COMMAND_TYPE_USE_INTENT => {
                world_object::encode_use_intent(&world_object::WorldObjectTarget {
                    placement: vec![1; oteryn_protocol_oteryn::world_map::MAP_TARGET_BYTES],
                    expected_revision: 1,
                })
                .map_err(debug)?
            }
            item_rotate::COMMAND_TYPE_ITEM_ROTATE => {
                item_rotate::encode(&UseTarget::WorldObject(world_object::WorldObjectTarget {
                    placement: vec![1; oteryn_protocol_oteryn::world_map::MAP_TARGET_BYTES],
                    expected_revision: 1,
                }))
                .map_err(|error| format!("{error:?}"))?
            }
            browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT => {
                browse_field::encode_browse_field_intent(&browse_field::BrowseFieldIntent::Open {
                    position: item_view::WorldTilePosition {
                        x: 300,
                        y: 300,
                        floor: 7,
                    },
                })
                .map_err(|error| format!("{error:?}"))?
            }
            _ => return Err("unexpected autowalk command".into()),
        };
        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: 1,
                command_type,
                payload: &payload,
            },
        )?;
        Ok((owner, session, stream, client, frame))
    }

    async fn woken_autowalk(command_type: u32, step_timeout: bool) -> TestResult {
        tokio::time::pause();
        let (owner, mut session, mut stream, mut client, frame) =
            walk_setup(command_type, step_timeout).await?;
        crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
        let next = poll::Next::Frame(session.frames.next(&mut stream).await);
        issue(&mut stream, &owner, &mut session, next).await?;
        let parked = session
            .buffered
            .as_ref()
            .ok_or("first command did not park")?;
        let cutoff = parked
            .admission
            .execution_deadline
            .ok_or("retained cutoff")?;
        assert_eq!(owner.action_calls.get(), 0);
        assert_eq!(owner.steps.get(), 0);
        // The fixture returns busy once. Use the normal retry timer to wake the park.
        let wake = parked.wait(None).await;
        assert_eq!(wake, ParkWake::Turn);
        issue(&mut stream, &owner, &mut session, poll::Next::StepDue(wake)).await?;
        assert!(tokio::time::Instant::now() >= cutoff);
        assert_eq!(
            owner.steps.get(),
            if step_timeout { 1 } else { 2 },
            "pacing must allow a second step, unless its input acquisition times out"
        );
        assert_eq!(owner.action_calls.get(), if step_timeout { 1 } else { 2 });
        assert_eq!(command_result(&mut client).await?.0, 1);
        if !step_timeout {
            assert!(session.buffered.is_none());
            return Ok(());
        }

        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: 2,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &world_spatial::encode_step_intent(StepDirection::East),
            },
        )?;
        crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
        let next = poll::Next::Frame(session.frames.next(&mut stream).await);
        issue(&mut stream, &owner, &mut session, next).await?;
        assert!(
            session.buffered.is_none(),
            "expired autowalk left the manual STEP waiting on its claim"
        );
        assert_eq!(
            command_result(&mut client).await?,
            (
                2,
                CommandStatus::Accepted,
                world_spatial::encode_step_result(StepDisposition::Moved),
            )
        );
        Ok(())
    }

    async fn successor_after_due_prefix(command_type: u32, with_ack: bool) -> TestResult {
        tokio::time::pause();
        let (owner, mut session, mut stream, mut client, frame) =
            walk_setup(command_type, false).await?;
        owner.busy.set(false);
        let ledger = SessionCommands::default();
        session.commands =
            SessionCommandStream::open(Some(&ledger), &session.admitted).ok_or("ledger")?;
        let ack = if with_ack {
            let probe = session.liveness.tick().map_err(|_| "probe")?;
            Some(oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0)?)
        } else {
            None
        };
        write_frame(&mut client, &frame).await?;
        {
            let next = poll::Next::Frame(session.frames.next(&mut stream).await);
            let mut dispatch = std::pin::pin!(issue(&mut stream, &owner, &mut session, next));
            tokio::select! {
                result = &mut dispatch => return result.and(Err("walk ended before pacing".into())),
                () = owner.step_started.notified() => {}
            }
            assert_eq!(owner.steps.get(), 1);

            // Consume one retry while the second STEP is still paced. The timer
            // then wins arbitration before any frame in the following batch.
            write_frame(&mut client, &frame).await?;
            let pending = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(dispatch.as_mut().poll(cx).is_pending())
            })
            .await;
            assert!(pending);
            tokio::time::advance(PACE + Duration::from_millis(1)).await;
            for _ in 0..(65 - usize::from(with_ack)) {
                write_frame(&mut client, &frame).await?;
            }
            if let Some(ack) = ack {
                write_frame(&mut client, &ack).await?;
            }
            let successor = command_frame(
                1,
                2,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &world_spatial::encode_step_intent(StepDirection::East),
            )
            .map_err(debug)?;
            write_frame(&mut client, &successor).await?;
            dispatch.await?;
        }

        assert_eq!(
            owner.steps.get(),
            1,
            "due walk stepped before its successor"
        );
        assert_eq!(owner.action_calls.get(), 1, "original action retried");
        assert_eq!(command_result(&mut client).await?.0, 1);
        dispatch_next(&mut stream, &owner, &mut session)
            .await
            .map_err(debug)?;
        assert_eq!(
            command_result(&mut client).await?,
            (
                2,
                CommandStatus::Accepted,
                world_spatial::encode_step_result(StepDisposition::Moved),
            )
        );
        Ok(())
    }

    async fn due_retry_flood(command_type: u32) -> TestResult {
        tokio::time::pause();
        let (owner, mut session, mut stream, mut client, frame) =
            walk_setup(command_type, false).await?;
        owner.busy.set(false);
        let ledger = SessionCommands::default();
        session.commands =
            SessionCommandStream::open(Some(&ledger), &session.admitted).ok_or("ledger")?;
        session.liveness = Liveness::new(LivenessPolicy {
            missed_limit: IDLE_LIVENESS.missed_limit * 2,
            ..IDLE_LIVENESS
        });
        let idle_before = owner.idle_checks.get();
        let closure_before = owner.closure_checks.get();
        write_frame(&mut client, &frame).await?;

        // Keep the same ordinal readable from the first STEP through the wire result.
        // The producer waits on readiness and has no frame-count cutoff.
        let flood = async {
            owner.step_started.notified().await;
            loop {
                if let Err(error) = write_frame(&mut client, &frame).await {
                    return error;
                }
            }
        };
        let dispatch = async {
            let next = poll::Next::Frame(session.frames.next(&mut stream).await);
            issue(&mut stream, &owner, &mut session, next).await
        };
        tokio::select! {
            result = tokio::time::timeout(IDLE_LIVENESS.interval * 4, dispatch) => {
                result.map_err(|_| format!(
                    "retry flood starved autowalk: steps={}, actions={}, idle={}, closure={}",
                    owner.steps.get(), owner.action_calls.get(),
                    owner.idle_checks.get() - idle_before,
                    owner.closure_checks.get() - closure_before,
                ))??;
            }
            error = flood => return Err(error.into()),
        }
        assert_eq!(owner.steps.get(), 2);
        assert_eq!(
            owner.action_calls.get(),
            2,
            "arrival must reach the original owner"
        );
        assert!(owner.idle_checks.get() > idle_before);
        assert!(owner.closure_checks.get() > closure_before);
        assert!(matches!(
            tokio::task::unconstrained(ready_input(
                &mut stream, &mut session.frames, &mut session.held, Some(0)
            )).await,
            Some(poll::Next::Frame(Ok(retry))) if retry == frame
        ));

        let mut frames = FrameReader::default();
        let mut probe = None;
        loop {
            let bytes =
                tokio::time::timeout(IDLE_LIVENESS.interval, frames.next(&mut client)).await??;
            let message = decode_wire_envelope(&bytes)?;
            match message.message_type() {
                MessageType::LivenessProbe => {
                    probe = Some(oteryn_protocol_oteryn::decode_liveness_probe(
                        message.payload(),
                    )?);
                }
                MessageType::CommandResult => {
                    assert_eq!(decode_command_result(message.payload())?.command_id, 1);
                    assert!(probe.is_some(), "a probe must precede the arrival result");
                    return Ok(());
                }
                _ => {}
            }
        }
    }

    #[test]
    fn autowalk_due_retry_flood_item_move_reaches_arrival() -> TestResult {
        run_connection_test(|| due_retry_flood(item_view::COMMAND_TYPE_ITEM_MOVE_INTENT))
    }

    #[test]
    fn autowalk_due_retry_flood_use_reaches_arrival() -> TestResult {
        run_connection_test(|| due_retry_flood(COMMAND_TYPE_USE_INTENT))
    }

    #[test]
    fn autowalk_due_retry_flood_item_rotate_reaches_arrival() -> TestResult {
        run_connection_test(|| due_retry_flood(item_rotate::COMMAND_TYPE_ITEM_ROTATE))
    }

    #[test]
    fn autowalk_due_retry_flood_browse_field_reaches_arrival() -> TestResult {
        run_connection_test(|| due_retry_flood(browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT))
    }

    #[test]
    fn autowalk_due_prefix_item_move_cancels_before_step() -> TestResult {
        run_connection_test(|| {
            successor_after_due_prefix(item_view::COMMAND_TYPE_ITEM_MOVE_INTENT, false)
        })
    }

    #[test]
    fn autowalk_due_prefix_use_cancels_before_step() -> TestResult {
        run_connection_test(|| successor_after_due_prefix(COMMAND_TYPE_USE_INTENT, true))
    }

    #[test]
    fn autowalk_due_prefix_item_rotate_cancels_before_step() -> TestResult {
        run_connection_test(|| {
            successor_after_due_prefix(item_rotate::COMMAND_TYPE_ITEM_ROTATE, false)
        })
    }

    #[test]
    fn autowalk_due_prefix_browse_field_cancels_before_step() -> TestResult {
        run_connection_test(|| {
            successor_after_due_prefix(browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT, true)
        })
    }

    #[test]
    fn expired_autowalk_item_move_releases_step_clock() -> TestResult {
        run_connection_test(|| woken_autowalk(item_view::COMMAND_TYPE_ITEM_MOVE_INTENT, true))
    }

    #[test]
    fn expired_autowalk_use_releases_step_clock() -> TestResult {
        run_connection_test(|| woken_autowalk(COMMAND_TYPE_USE_INTENT, true))
    }

    #[test]
    fn expired_autowalk_item_rotate_releases_step_clock() -> TestResult {
        run_connection_test(|| woken_autowalk(item_rotate::COMMAND_TYPE_ITEM_ROTATE, true))
    }

    #[test]
    fn expired_autowalk_browse_field_releases_step_clock() -> TestResult {
        run_connection_test(|| woken_autowalk(browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT, true))
    }
    #[test]
    fn woken_autowalk_item_move_reaches_arrival_after_cutoff() -> TestResult {
        run_connection_test(|| woken_autowalk(item_view::COMMAND_TYPE_ITEM_MOVE_INTENT, false))
    }

    #[test]
    fn woken_autowalk_use_reaches_arrival_after_cutoff() -> TestResult {
        run_connection_test(|| woken_autowalk(COMMAND_TYPE_USE_INTENT, false))
    }

    #[test]
    fn woken_autowalk_item_rotate_reaches_arrival_after_cutoff() -> TestResult {
        run_connection_test(|| woken_autowalk(item_rotate::COMMAND_TYPE_ITEM_ROTATE, false))
    }

    #[test]
    fn woken_autowalk_browse_field_reaches_arrival_after_cutoff() -> TestResult {
        run_connection_test(|| {
            woken_autowalk(browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT, false)
        })
    }
}

#[test]
fn autowalk_previous_ordinal_replay_preserves_pending_walk() -> TestResult {
    super::super::poll::tests::run(|| async {
        use super::super::poll::tests::{SlowSerene, admitted, observation};
        use crate::gameplay_transport::session_ingress::{
            CommandAction, SessionCommandStream, SessionCommands,
        };
        use oteryn_protocol_oteryn::{
            ClientCommandValue, ClientCommandView, encode_client_command,
        };

        let authority = SlowSerene::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut admitted = admitted()?;
        let actor = admitted.runtime_actor.ok_or("fixture actor")?;
        let mut session = setup::prepare(
            &mut server,
            &mut admitted,
            &authority,
            IDLE_LIVENESS,
            actor,
            observation(),
            integrity::Integrity::default(),
        )
        .await
        .map_err(|_| "prepare connection")?;
        let ledger = SessionCommands::default();
        session.commands = SessionCommandStream::open(Some(&ledger), &admitted)
            .ok_or("open retained command stream")?;
        let generation = session.generation;
        assert!(matches!(
            session.commands.begin(1, generation, 0, false),
            Ok(CommandAction::Execute)
        ));
        let result = encode_command_result(generation, 1, 1, CommandStatus::Accepted, &[])?;
        session
            .commands
            .terminalize(1, &result)
            .ok_or("retain command 1")?;
        session.sequence = 1;
        session.admitted.continuity.server_sequence = 1;
        assert!(matches!(
            session.commands.begin_command(
                ClientCommandView {
                    command_id: 2,
                    command_type: COMMAND_TYPE_USE_INTENT,
                    payload: &[],
                },
                &session.admitted,
                1,
                false,
            ),
            Ok(CommandAction::Execute)
        ));

        let command = ClientCommandValue {
            command_id: 1,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                StepDirection::East,
            ),
        };
        assert!(
            session
                .selected_capabilities
                .command_selected(command.command_type)
        );
        let frame = encode_client_command(generation, &command)?;
        write_frame(&mut client, &frame).await?;
        let due = tokio::time::Instant::now() + Duration::from_millis(1);
        let mut lookahead = WalkLookahead::default();
        assert!(
            wait_until(
                &mut server,
                &authority,
                &mut session,
                2,
                due,
                &mut lookahead
            )
            .await
            .map_err(|_| "wait for walk")?,
            "a replay of command 1 must leave walk 2 active"
        );
        let successor = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: 3,
                ..command
            },
        )?;
        write_frame(&mut client, &successor).await?;
        let retry_at = tokio::time::Instant::now() + WALK_USE_RETRY_DELAY;
        assert!(
            !wait_until(
                &mut server,
                &authority,
                &mut session,
                2,
                retry_at,
                &mut lookahead
            )
            .await
            .map_err(|_| "wait to retry USE")?,
            "manual step 3 must cancel walk 2 before the USE retry"
        );
        assert!(tokio::time::Instant::now() < retry_at);
        let result = encode_command_result(
            generation,
            session.sequence + 1,
            2,
            CommandStatus::Rejected,
            &[],
        )?;
        session
            .commands
            .terminalize(2, &result)
            .ok_or("complete walk 2")?;
        session.sequence += 1;
        dispatch_next(&mut server, &authority, &mut session).await?;
        assert_eq!(session.commands.next_command_id(), 4);

        let mut frames = FrameReader::default();
        let replay = read_result(&mut frames, &mut client).await?;
        assert_eq!((replay.0, replay.1), (1, CommandStatus::DuplicateReplay));
        let step = read_result(&mut frames, &mut client).await?;
        assert_eq!((step.0, step.1), (3, CommandStatus::Rejected));
        Ok(())
    })
    .map_err(|error| error.to_string().into())
}

#[test]
fn autowalk_unselected_receipt_successor_preserves_pending_walk() -> TestResult {
    super::super::poll::tests::run(|| async {
        use super::super::poll::tests::{SlowSerene, admitted, observation};
        let authority = SlowSerene::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut admitted = admitted()?;
        let actor = admitted.runtime_actor.ok_or("fixture actor")?;
        let mut session = setup::prepare(
            &mut server, &mut admitted, &authority, IDLE_LIVENESS, actor,
            observation(), integrity::Integrity::default(),
        ).await.map_err(|_| "prepare connection")?;
        let command = oteryn_protocol_oteryn::ClientCommandValue {
            command_id: 2,
            command_type: oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
            payload: &[],
        };
        assert!(!session.selected_capabilities.command_selected(command.command_type));
        let frame = oteryn_protocol_oteryn::encode_client_command(session.generation, &command)?;
        let duplicate = oteryn_protocol_oteryn::encode_client_command(
            session.generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: command.command_id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(StepDirection::East),
            },
        )?;
        write_frame(&mut client, &frame).await?;
        write_frame(&mut client, &duplicate).await?;
        let due = tokio::time::Instant::now() + Duration::from_millis(1);
        let mut lookahead = WalkLookahead::default();
        assert!(wait_until(&mut server, &authority, &mut session, 1, due, &mut lookahead)
            .await.map_err(|_| "wait for walk")?);
        assert!(session.held.iter().map(|entry| &entry.0).eq([&frame, &duplicate]));
        Ok(())
    }).map_err(|error| error.to_string().into())
}

use crate::foundation::{MovementActorFixture, MovementLocalPosition, MovementPositionSnapshot};
use crate::gameplay_transport::container_view::ContainerObservation;
use crate::gameplay_transport::session_ingress::{SessionCommandStream, SessionCommands};
use oteryn_protocol_oteryn::browse_field::{
    BrowseFieldIntent, COMMAND_TYPE_BROWSE_FIELD_INTENT, encode_browse_field_intent,
};
use oteryn_protocol_oteryn::container_tree::{ContainerViewOutcome, decode_container_view_result};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::{ClientCommandValue, decode_command_result, encode_client_command};
use std::cell::{Cell, RefCell};
use tokio::io::DuplexStream;

type WireResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

async fn dispatch_next(
    stream: &mut DuplexStream,
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
) -> WireResult {
    loop {
        let next = poll::next(stream, authority, session).await;
        if let Some(input) = inbound::receive(stream, authority, session, next)
            .await
            .map_err(|_| "read next command")?
        {
            return command::execute(stream, authority, session, input)
                .await
                .map_err(|end| match end {
                    ServeEnd::Closed(error) => format!("dispatch next command: {error}").into(),
                    _ => "dispatch next command".into(),
                });
        }
    }
}

async fn read_result(
    frames: &mut FrameReader,
    client: &mut DuplexStream,
) -> WireResult<(u64, CommandStatus, Vec<u8>)> {
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let frame = frames.next(client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload())?;
                return Ok((result.command_id, result.status, result.payload.to_vec()));
            }
        }
    })
    .await?
}

fn command_frame(generation: u64, id: u64, kind: u32, payload: &[u8]) -> WireResult<Vec<u8>> {
    Ok(encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload,
        },
    )?)
}

#[test]
fn autowalk_due_scan_dispatches_successor_after_ack_and_pending_retries() -> TestResult {
    run_due_scan(1, true, false)
}

#[test]
fn autowalk_due_scan_checks_successor_after_sixty_four_retries() -> TestResult {
    run_due_scan(MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP, false, false)
}

#[test]
fn autowalk_due_scan_yields_and_resumes_with_retries_still_readable() -> TestResult {
    run_due_scan(MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP * 4, false, true)
}

fn run_due_scan(retry_count: usize, with_ack: bool, expect_yield: bool) -> TestResult {
    run_connection_test(move || async move {
        due_scan(retry_count, with_ack, expect_yield)
            .await
            .map_err(|error| error.to_string().into())
    })
}

async fn due_scan(retry_count: usize, with_ack: bool, expect_yield: bool) -> WireResult {
    tokio::time::pause();
    use super::super::poll::tests::{SlowSerene, admitted, observation};
    let authority = SlowSerene::default();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut admitted = admitted()?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let mut session = setup::prepare(
        &mut server,
        &mut admitted,
        &authority,
        IDLE_LIVENESS,
        actor,
        observation(),
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "prepare")?;
    let ledger = SessionCommands::default();
    session.commands = SessionCommandStream::open(Some(&ledger), &admitted).ok_or("ledger")?;
    assert!(matches!(
        session.commands.begin(1, 1, 0, false),
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Execute)
    ));
    session.cadence.reset();
    session.serene = None;
    let retry = command_frame(1, 1, COMMAND_TYPE_USE_INTENT, &[])?;
    let step = command_frame(
        1,
        2,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &oteryn_protocol_oteryn::world_spatial::encode_step_intent(StepDirection::East),
    )?;
    write_frame(&mut client, &retry).await?;
    if with_ack {
        let probe = session.liveness.tick().map_err(|_| "probe")?;
        let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0)?;
        write_frame(&mut client, &ack).await?;
    }
    for _ in 0..retry_count {
        write_frame(&mut client, &retry).await?;
    }
    write_frame(&mut client, &step).await?;
    let mut lookahead = WalkLookahead::default();
    let turn_due = {
        let mut wait = std::pin::pin!(wait_until(
            &mut server,
            &authority,
            &mut session,
            1,
            tokio::time::Instant::now() - Duration::from_millis(10),
            &mut lookahead,
        ));
        if expect_yield {
            assert!(
                std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(wait.as_mut().poll(cx).is_pending())
                })
                .await,
                "a long scan must yield cooperatively"
            );
        }
        wait.await.map_err(|_| "wait for successor")?
    };
    assert!(!turn_due, "the selected successor must cancel the walk");
    assert_eq!(session.held.len(), 1);
    let result = encode_command_result(1, session.sequence + 1, 1, CommandStatus::Rejected, &[])?;
    session
        .commands
        .terminalize(1, &result)
        .ok_or("complete original")?;
    session.sequence += 1;
    dispatch_next(&mut server, &authority, &mut session).await?;
    let result = read_result(&mut FrameReader::default(), &mut client).await?;
    assert_eq!((result.0, result.1), (2, CommandStatus::Rejected));
    Ok(())
}

const FIELD: WorldTilePosition = WorldTilePosition {
    x: 3,
    y: 0,
    floor: 7,
};

struct BrowseOwner {
    commands: SessionCommands,
    position: MovementPositionSnapshot,
    reads: Cell<usize>,
    steps: Cell<usize>,
    guard_busy: Cell<bool>,
    arrival_busy: Cell<bool>,
    map_snapshot_due: Cell<bool>,
    disconnect: RefCell<Option<(DuplexStream, bool)>>,
}

impl FreshAdmissionAuthority for BrowseOwner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(super::super::poll::tests::observation())
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        if self.guard_busy.replace(false) {
            return Err(crate::durability::DurabilityError::HolderBusy(
                crate::gameplay_transport::HolderBusy::for_test(),
            ));
        }
        Ok(())
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        Some(Default::default())
    }

    async fn observe_character_equipment(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<
        Vec<(
            oteryn_protocol_oteryn::item_view::EquipmentSlot,
            crate::gameplay_transport::item_view::ViewItem,
        )>,
    > {
        Some(Vec::new())
    }

    async fn observe_world_map(
        &self,
        _: ExactActorRef,
        view: &mut SessionMapView,
        _: &mut SessionItemView,
    ) -> Option<
        Result<
            Option<crate::gameplay_transport::world_map::MapUpdate>,
            crate::gameplay_transport::world_map::MapViewError,
        >,
    > {
        use oteryn_protocol_oteryn::world_map::{
            MapViewHeader, WorldMapViewSnapshot, encode_world_map_snapshot,
        };
        if !self.map_snapshot_due.replace(false) {
            return Some(Ok(None));
        }
        let revision = view.revision().checked_add(1)?;
        let observation = super::super::poll::tests::observation();
        let payload = encode_world_map_snapshot(&WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: observation.content_generation,
                bundle_digest: [8; 32],
                reset_epoch: 0,
                origin: observation.actor_position,
                first_visible_floor: 7,
            },
            tiles: Vec::new(),
        })
        .ok()?;
        *view = SessionMapView::starting_after(revision);
        Some(Ok(Some(
            crate::gameplay_transport::world_map::MapUpdate::Snapshot(
                crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
                    domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                    revision,
                    snapshot_type: 1,
                    payload,
                },
            ),
        )))
    }

    async fn observe_container(
        &self,
        _: ExactActorRef,
        _: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        _: ItemKey,
    ) -> Option<ContainerObservation> {
        self.reads.set(self.reads.get() + 1);
        if self.steps.get() == 0 {
            return Some(ContainerObservation::TooFar);
        }
        if self.arrival_busy.replace(false) {
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            return None;
        }
        Some(ContainerObservation::BrowseField {
            position: FIELD,
            entries: vec![],
            lease: None,
        })
    }

    async fn item_walk_route(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: AutoWalkTarget,
    ) -> Result<Option<crate::gameplay_transport::AutoWalkRoute>, ()> {
        Ok(Some(crate::gameplay_transport::AutoWalkRoute {
            deferred: false,
            follow: None,
            expected: self.position,
            steps: [StepDirection::East].into(),
        }))
    }

    async fn item_walk_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        expected: MovementPositionSnapshot,
        _: StepDirection,
        _: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<Duration>,
        Option<MovementPositionSnapshot>,
    ) {
        self.steps.set(self.steps.get() + 1);
        let movement_output = self
            .disconnect
            .borrow()
            .as_ref()
            .is_some_and(|(_, movement)| *movement);
        if movement_output {
            self.disconnect.borrow_mut().take();
        }
        (
            StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: movement_output.then(super::super::poll::tests::observation),
            },
            Some(crate::gameplay_transport::COMMAND_HOLDER_WINDOW * 2),
            Some(expected),
        )
    }

    async fn item_walk_valid(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        expected: MovementPositionSnapshot,
    ) -> bool {
        expected == self.position
    }

    async fn account_closure_check(&self, _: AdmittedSession) -> bool {
        if self.steps.get() != 0 {
            self.disconnect.borrow_mut().take();
        }
        false
    }
}

async fn browse_setup() -> WireResult<(BrowseOwner, ServeState, DuplexStream, DuplexStream)> {
    use super::super::poll::tests::{admitted, observation};
    let mut admitted = admitted()?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 12, 14, 18, 230],
    )
    .ok_or("browse selection")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let position = MovementActorFixture::new(
        MovementLocalPosition {
            x: 0,
            y: 0,
            floor: 7,
        },
        false,
    )
    .and_then(|fixture| fixture.current_position())
    .map_err(|error| format!("{error:?}"))?;
    let authority = BrowseOwner {
        commands: SessionCommands::default(),
        position,
        reads: Cell::new(0),
        steps: Cell::new(0),
        guard_busy: Cell::new(false),
        arrival_busy: Cell::new(false),
        map_snapshot_due: Cell::new(true),
        disconnect: RefCell::default(),
    };
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let mut session = setup::prepare(
        &mut server,
        &mut admitted,
        &authority,
        IDLE_LIVENESS,
        actor,
        observation(),
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "prepare browse")?;
    session.cadence.reset();
    Ok((authority, session, server, client))
}

fn browse_frame(generation: u64) -> WireResult<Vec<u8>> {
    let payload = encode_browse_field_intent(&BrowseFieldIntent::Open { position: FIELD })
        .map_err(|err| format!("{err:?}"))?;
    command_frame(generation, 1, COMMAND_TYPE_BROWSE_FIELD_INTENT, &payload)
}

#[test]
fn autowalk_held_browse_retries_a_busy_guard() -> TestResult {
    super::super::poll::tests::run(|| browse_retry(true)).map_err(|error| error.to_string().into())
}

#[test]
fn autowalk_browse_retries_a_busy_arrival() -> TestResult {
    super::super::poll::tests::run(|| browse_retry(false)).map_err(|error| error.to_string().into())
}

async fn browse_retry(guard: bool) -> WireResult {
    let (authority, mut session, mut server, mut client) = browse_setup().await?;
    authority.guard_busy.set(guard);
    authority.arrival_busy.set(!guard);
    write_frame(&mut client, &browse_frame(1)?).await?;
    if guard {
        let frame = session.frames.next(&mut server).await?;
        session
            .held
            .push_back((frame, false, tokio::time::Instant::now()));
        tokio::time::advance(crate::gameplay_transport::COMMAND_HOLDER_WINDOW * 2).await;
    }
    dispatch_next(&mut server, &authority, &mut session).await?;
    assert!(session.buffered.is_some(), "busy browse must park");
    assert_eq!(authority.steps.get(), usize::from(!guard));
    assert_eq!(authority.reads.get(), if guard { 0 } else { 2 });
    dispatch_next(&mut server, &authority, &mut session).await?;
    assert_eq!(
        authority.steps.get(),
        1,
        "browse must complete exactly one walk"
    );
    assert_eq!(
        authority.reads.get(),
        if guard { 2 } else { 3 },
        "retry must reach the owner"
    );
    let result = read_result(&mut FrameReader::default(), &mut client).await?;
    assert_eq!((result.0, result.1), (1, CommandStatus::Accepted));
    assert_eq!(
        decode_container_view_result(&result.2).map_err(|err| format!("{err:?}"))?,
        ContainerViewOutcome::Opened
    );
    Ok(())
}

#[test]
fn autowalk_browse_resumes_after_movement_output_failure() -> TestResult {
    super::super::poll::tests::run(|| browse_resume(true)).map_err(|error| error.to_string().into())
}

#[test]
fn autowalk_browse_resumes_after_probe_output_failure() -> TestResult {
    super::super::poll::tests::run(|| browse_resume(false))
        .map_err(|error| error.to_string().into())
}

async fn browse_resume(movement: bool) -> WireResult {
    let (authority, mut session, mut server, mut client) = browse_setup().await?;
    write_frame(&mut client, &browse_frame(1)?).await?;
    authority.disconnect.replace(Some((client, movement)));
    session.visibility = None;
    session.cadence = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(100),
        IDLE_LIVENESS.interval,
    );
    let event = poll::next(&mut server, &authority, &mut session).await;
    let input = inbound::receive(&mut server, &authority, &mut session, event)
        .await
        .map_err(|_| "browse input")?
        .ok_or("browse frame")?;
    assert!(matches!(
        command::execute(&mut server, &authority, &mut session, input).await,
        Err(ServeEnd::Disconnected)
    ));
    assert_eq!(authority.steps.get(), 1);
    assert_eq!(
        authority.reads.get(),
        1,
        "browse retry must remain unissued"
    );
    assert!(
        authority.disconnect.borrow().is_none(),
        "peer closed on the intended output path"
    );

    let mut admitted = session.admitted;
    drop(session);
    authority
        .commands
        .recover_trade_continuity(&mut admitted)
        .ok_or("recover browse continuity")?;
    assert!(
        authority.commands.resumable(&admitted),
        "browse must release the resume barrier"
    );
    admitted.continuity.connection_generation += 1;
    authority.map_snapshot_due.set(true);
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut resumed = setup::prepare(
        &mut server,
        &mut admitted,
        &authority,
        IDLE_LIVENESS,
        actor,
        super::super::poll::tests::observation(),
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "prepare resumed connection")?;
    write_frame(&mut client, &browse_frame(2)?).await?;
    dispatch_next(&mut server, &authority, &mut resumed).await?;
    let replay = read_result(&mut FrameReader::default(), &mut client).await?;
    assert_eq!((replay.0, replay.1), (1, CommandStatus::DuplicateReplay));
    assert_eq!(
        decode_container_view_result(&replay.2).map_err(|err| format!("{err:?}"))?,
        ContainerViewOutcome::TooFar
    );
    assert_eq!(authority.reads.get(), 1);
    Ok(())
}
