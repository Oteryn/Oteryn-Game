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
    super::super::poll::tests::run(|| async {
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
        let probe = session.liveness.tick().map_err(|_| "probe")?;
        let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0)?;
        let step = command_frame(
            1,
            2,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &oteryn_protocol_oteryn::world_spatial::encode_step_intent(StepDirection::East),
        )?;
        for frame in [&retry, &ack, &retry, &step] {
            write_frame(&mut client, frame).await?;
        }
        assert!(
            !wait_until(
                &mut server,
                &authority,
                &mut session,
                1,
                tokio::time::Instant::now() - Duration::from_millis(10),
                &mut WalkLookahead::default(),
            )
            .await
            .map_err(|_| "wait for successor")?,
            "ACK and retransmission must not hide the ready step"
        );
        let result =
            encode_command_result(1, session.sequence + 1, 1, CommandStatus::Rejected, &[])?;
        session
            .commands
            .terminalize(1, &result)
            .ok_or("complete original")?;
        session.sequence += 1;
        dispatch_next(&mut server, &authority, &mut session).await?;
        let result = read_result(&mut FrameReader::default(), &mut client).await?;
        assert_eq!((result.0, result.1), (2, CommandStatus::Rejected));
        Ok(())
    })
    .map_err(|error| error.to_string().into())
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
