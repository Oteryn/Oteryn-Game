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
            match ready_input(&mut server, &mut frames, &mut held, false).await {
                Some(poll::Next::Held(frame, behind_step, _)) => {
                    assert_eq!(frame, [1, 2]);
                    assert!(behind_step);
                }
                _ => return Err("held client input must keep priority".into()),
            }
            match ready_input(&mut server, &mut frames, &mut held, false).await {
                Some(poll::Next::Frame(frame)) => assert_eq!(frame?, [7, 8, 9]),
                _ => {
                    return Err(
                        "complete client frame must reach normal cancellation handling".into(),
                    );
                }
            }
            assert!(
                ready_input(&mut server, &mut frames, &mut held, false)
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
                ready_input(&mut server, &mut frames, &mut held, false)
                    .await
                    .is_none()
            );
            client.write_all(&[0, 3, 7]).await?;
            assert!(
                ready_input(&mut server, &mut frames, &mut held, false)
                    .await
                    .is_none()
            );
            client.write_all(&[8, 9]).await?;
            match ready_input(&mut server, &mut frames, &mut held, false).await {
                Some(poll::Next::Frame(frame)) => assert_eq!(frame?, [7, 8, 9]),
                _ => return Err("partial frame must remain buffered across the deadline".into()),
            }
            drop(client);
            assert!(matches!(
                ready_input(&mut server, &mut frames, &mut held, false).await,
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
        clock: RefCell<ChannelAttackStates>,
    }

    impl FreshAdmissionAuthority for Owner {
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
            LoopMoveResult::TooFar
        }

        async fn observe_container(
            &self,
            _: ExactActorRef,
            _: Option<CurrentCharacterItemFence>,
            _: ItemKey,
        ) -> Option<ContainerObservation> {
            Some(ContainerObservation::TooFar)
        }

        async fn rotate_item(
            &self,
            _: AdmittedSession,
            _: u64,
            _: crate::gameplay_transport::item_rotate::Target,
            _: &[u8],
        ) -> Option<UseDisposition> {
            Some(UseDisposition::TooFar)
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
            (moved(), Some(PACE), Some(expected))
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

    async fn expired_autowalk(command_type: u32) -> TestResult {
        tokio::time::pause();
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
        let (mut stream, mut client) = tokio::io::duplex(1 << 20);
        let mut session = setup::prepare(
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
            COMMAND_TYPE_USE_INTENT => world_object::encode_use_item_intent(handle),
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
        // The fixture returns busy once. Use the normal retry timer to wake the park.
        let wake = parked.wait(None).await;
        assert_eq!(wake, ParkWake::Turn);
        issue(&mut stream, &owner, &mut session, poll::Next::StepDue(wake)).await?;
        assert!(tokio::time::Instant::now() >= cutoff);
        assert_eq!(
            owner.steps.get(),
            1,
            "the second paced step must miss the cutoff"
        );
        assert_eq!(command_result(&mut client).await?.0, 1);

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

    #[test]
    fn expired_autowalk_item_move_releases_step_clock() -> TestResult {
        run_connection_test(|| expired_autowalk(item_view::COMMAND_TYPE_ITEM_MOVE_INTENT))
    }

    #[test]
    fn expired_autowalk_use_releases_step_clock() -> TestResult {
        run_connection_test(|| expired_autowalk(COMMAND_TYPE_USE_INTENT))
    }

    #[test]
    fn expired_autowalk_item_rotate_releases_step_clock() -> TestResult {
        run_connection_test(|| expired_autowalk(item_rotate::COMMAND_TYPE_ITEM_ROTATE))
    }

    #[test]
    fn expired_autowalk_browse_field_releases_step_clock() -> TestResult {
        run_connection_test(|| expired_autowalk(browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT))
    }
}
