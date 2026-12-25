//! Visibility completion must leave room for input after a slow browse owner read.

use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::container_view::ContainerObservation;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use crate::gameplay_transport::item_view::{InventoryItems, ItemViewSnapshotDomain, ViewItem};
use crate::gameplay_transport::world_map::{MapUpdate, MapViewError};
use crate::gameplay_transport::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::browse_field::{
    BrowseFieldIntent, COMMAND_TYPE_BROWSE_FIELD_INTENT, encode_browse_field_intent,
};
use oteryn_protocol_oteryn::container_tree::{
    COMMAND_TYPE_CONTAINER_VIEW_INTENT, ContainerViewIntent, encode_container_view_intent,
};
use oteryn_protocol_oteryn::item_view::{
    COMMAND_TYPE_ITEM_MOVE_INTENT, EquipmentSlot, ItemMoveDestination, ItemMoveIntent,
    ItemMoveOutcome, WorldTilePosition, decode_item_move_result, encode_item_move_intent,
};
use oteryn_protocol_oteryn::world_map::{
    MapViewHeader, WorldMapViewSnapshot, encode_world_map_snapshot,
};
use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
use std::cell::Cell;
use std::num::NonZeroU32;
use tokio::io::DuplexStream;

#[path = "inbound/portal_connection_tests.rs"]
mod portal_connection_tests;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn frame_error_classifies_serve_termination() -> TestResult {
    use std::io::{Error, ErrorKind};
    use tokio_rustls::rustls::{AlertDescription, Error as TlsError};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let authority = SlowOwner::default();
            let (mut server, _client) = tokio::io::duplex(1 << 20);
            let mut admitted = admitted(false)?;
            let actor = admitted.runtime_actor.ok_or("fixture actor")?;
            let mut session = runtime
                .block_on(setup::prepare(
                    &mut server,
                    &mut admitted,
                    &authority,
                    IDLE_LIVENESS,
                    actor,
                    observation(),
                    integrity::Integrity::default(),
                ))
                .map_err(|_| "prepare connection")?;

            const COMMAND: u8 = MessageType::ClientCommand as u8;
            // The serve end follows the read-error classification in `receive`.
            let cases: [(std::io::Result<&[u8]>, &str, &str); 8] = [
                (
                    Ok(&[0, 0, 0, 8, 8, COMMAND, 0xff]),
                    "kind=eof closed_by=peer_eof bytes_read=7 frame_type=7",
                    "closed:MalformedFrame",
                ),
                (
                    Err(ErrorKind::ConnectionReset.into()),
                    "kind=reset closed_by=peer_reset bytes_read=0",
                    "read_failed:ConnectionReset",
                ),
                (
                    Err(Error::new(
                        ErrorKind::InvalidData,
                        TlsError::AlertReceived(AlertDescription::DecodeError),
                    )),
                    "kind=tls_alert closed_by=peer_tls_alert bytes_read=0",
                    "read_failed:InvalidData",
                ),
                (
                    Ok(&[0, 0, 0, 0]),
                    "kind=length_limit closed_by=local_refusal bytes_read=4",
                    "closed:MalformedFrame",
                ),
                (
                    Err(Error::new(ErrorKind::InvalidData, TlsError::DecryptError)),
                    "kind=decode closed_by=local_refusal bytes_read=0",
                    "read_failed:InvalidData",
                ),
                (
                    Ok(&[0, 0, 0, 4, 8, COMMAND, 0x22, 0xff]),
                    "kind=decode closed_by=local_refusal bytes_read=8 frame_type=7",
                    "closed",
                ),
                (
                    Ok(&[0, 0, 0, 4, 8, 0x7f, 0x22, 0]),
                    "kind=unknown_frame_type closed_by=local_refusal bytes_read=8 frame_type=127",
                    "closed",
                ),
                (
                    Err(ErrorKind::BrokenPipe.into()),
                    "kind=unknown closed_by=unknown bytes_read=0",
                    "read_failed:BrokenPipe",
                ),
            ];
            for (input, expected, expected_end) in cases {
                session.frames = FrameReader::default();
                let frame = match input {
                    Ok(mut bytes) => runtime.block_on(session.frames.next(&mut bytes)),
                    Err(error) => Err(error),
                };
                let read_failed = frame.is_err();
                let mut end = None;
                let lines = oteryn_error_codes::capture(|| {
                    end = Some(runtime.block_on(receive(
                        &mut server,
                        &authority,
                        &mut session,
                        Next::Frame(frame),
                    )));
                });
                let end = match end {
                    Some(Err(ServeEnd::Closed(error))) if read_failed => {
                        format!("closed:{error:?}")
                    }
                    Some(Err(ServeEnd::Closed(_))) => "closed".to_owned(),
                    Some(Err(ServeEnd::FrameReadFailed(kind))) if read_failed => {
                        format!("read_failed:{kind:?}")
                    }
                    Some(Err(ServeEnd::Disconnected)) => "disconnected".to_owned(),
                    _ => "other".to_owned(),
                };
                assert_eq!(end, expected_end, "{expected}");
                let mut events = lines.iter().filter_map(|line| {
                    line.split_once(" event=frame_error ")
                        .map(|(_, fields)| fields)
                });
                // A read failure also names its error kind, the pending command and frame length.
                let event = events.next().ok_or("frame_error event")?;
                if read_failed {
                    assert!(
                        event.starts_with(&format!("{expected} frame_error="))
                            && event.contains(" command_type="),
                        "{event}"
                    );
                } else {
                    assert_eq!(event, expected);
                }
                assert_eq!(events.next(), None);
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "frame error test thread panicked")?
}

const FIELD: WorldTilePosition = WorldTilePosition {
    x: 300,
    y: 300,
    floor: 7,
};

const MOVE_SOURCE: ItemKey = ItemKey::Instance([2; 16]);

fn observation() -> WorldSpatialObservation {
    WorldSpatialObservation {
        content_generation: [7; 32],
        actor_position: ActorPosition {
            x: FIELD.x,
            y: FIELD.y,
            floor: 7,
        },
    }
}

#[derive(Default)]
struct SlowOwner {
    idle_cue: Cell<bool>,
    slow_browse: Cell<bool>,
    named_refusal: Cell<Option<AdmissionRefusal>>,
    refuse_browse: Cell<bool>,
    visibility_delay: Cell<std::time::Duration>,
    vitals_delay: Cell<std::time::Duration>,
    browse_reads: Cell<usize>,
    sound_reads: Cell<usize>,
    step_calls: Cell<usize>,
    last_step: Cell<Option<StepDirection>>,
    pending_successor: Cell<Option<AdmittedSession>>,
    switch_checks: Cell<usize>,
    event_use_unknown: Cell<bool>,
    event_use_rejected: Cell<bool>,
    event_use_calls: Cell<usize>,
    move_once: Cell<bool>,
    map_failure: Cell<Option<MapViewError>>,
    probe_pass: Option<tokio::sync::Notify>,
    probe_pass_active: Cell<bool>,
    move_retry: Option<MoveRetry>,
    move_attempts: Cell<usize>,
    move_writes: Cell<usize>,
    move_recovered: Cell<usize>,
}

#[derive(Clone, Copy)]
enum MoveRetry {
    Precommit,
    Receipt,
}

impl FreshAdmissionAuthority for SlowOwner {
    async fn use_event_world_object(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        self.event_use_calls.set(self.event_use_calls.get() + 1);
        if self.event_use_unknown.replace(false) {
            return Err(());
        }
        // A busy or unreadable prewrite read is a definite, retryable refusal.
        if self.event_use_rejected.get() {
            return Ok(Some(UseOutcome::rejected()));
        }
        Ok(None)
    }

    async fn account_closure_check(&self, _: AdmittedSession) -> bool {
        if let Some(release) = &self.probe_pass {
            self.probe_pass_active.set(true);
            release.notified().await;
            self.probe_pass_active.set(false);
        }
        false
    }

    async fn observe_current_actor_movement_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        after: u64,
    ) -> Vec<(u64, crate::map::overlay::TilePos, u16)> {
        let Ok(current) = admitted(false) else {
            return Vec::new();
        };
        if current.runtime_actor != Some(actor) || current.game_session_id != session {
            return Vec::new();
        }
        self.observe_movement_effects(after)
    }
    fn observe_movement_effects(
        &self,
        after: u64,
    ) -> Vec<(u64, crate::map::overlay::TilePos, u16)> {
        if self.idle_cue.get() && after == 0 {
            vec![(
                1,
                crate::map::overlay::TilePos {
                    x: 300,
                    y: 300,
                    floor: 7,
                },
                11,
            )]
        } else {
            Vec::new()
        }
    }
    async fn step(&self, _actor: ExactActorRef, direction: StepDirection) -> StepOutcome {
        self.step_calls.set(self.step_calls.get() + 1);
        self.last_step.set(Some(direction));
        if self.move_once.replace(false) {
            let mut moved = observation();
            moved.actor_position.x += 1;
            return StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: Some(moved),
            };
        }
        StepOutcome::rejected()
    }

    async fn pending_activity_switch(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<crate::gameplay_transport::activity_runtime::ActivityConnectionSwitch>, ()>
    {
        let Some(destination) = self.pending_successor.get() else {
            return Ok(None);
        };
        if admitted.game_session_id == destination.game_session_id {
            return Ok(None);
        }
        let checks = self.switch_checks.get();
        self.switch_checks.set(checks + 1);
        if checks != 1 {
            return Ok(None);
        }
        self.pending_successor.set(None);
        use oteryn_protocol_oteryn::activity_scope::{
            ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
        };
        let payload = encode_activity_scope(&ActivityScopeSnapshot {
            handoff: uuid_v7(0x67),
            source_session: *admitted.game_session_id.as_bytes(),
            session: *destination.game_session_id.as_bytes(),
            scope: ActivityScope::Channel {
                world: *destination.world_id.as_bytes(),
                channel: *destination.channel_id.as_bytes(),
            },
            scope_generation: 1,
            connection_generation: 1,
            lease_generation: 1,
            // This authority-double transport fixture resumes with a bound
            // command1; acknowledged production handoffs have separate tests.
            requires_ack: false,
            selection: destination
                .continuity
                .selected_capabilities
                .as_slice()
                .to_vec(),
        })
        .map_err(|_| ())?;
        Ok(Some(
            crate::gameplay_transport::activity_runtime::ActivityConnectionSwitch {
                movement_effect_start: None,
                source: admitted,
                destination,
                payload,
            },
        ))
    }

    async fn observe_sounds(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _after: u64,
    ) -> Option<(
        u64,
        Vec<oteryn_protocol_oteryn::presentation::PresentationEvent>,
    )> {
        self.sound_reads.set(self.sound_reads.get() + 1);
        Some((1, Vec::new()))
    }

    async fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        let delay = self.visibility_delay.get();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        Some(observation())
    }

    async fn tick_vitals(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _continuity: &SessionContinuity,
    ) -> Option<(u64, crate::gameplay_transport::actor_spell::ActorVitals)> {
        let delay = self.vitals_delay.get();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        None
    }

    async fn observe_named_visible_entities(
        &self,
        actor: ExactActorRef,
    ) -> Option<ChannelEntities> {
        self.observe_named_visible_entities_result(actor).await.ok()
    }

    async fn observe_named_visible_entities_result(
        &self,
        actor: ExactActorRef,
    ) -> Result<ChannelEntities, AdmissionRefusal> {
        if let Some(refusal) = self.named_refusal.get() {
            return Err(refusal);
        }
        let mut channel = self
            .observe_visible_entities(actor)
            .await
            .ok_or(AdmissionRefusal::Rejected)?;
        for entity in &mut channel.entities {
            entity.display_name = Some(
                oteryn_protocol_oteryn::entity_names::EntityDisplayName::new("Observer")
                    .map_err(|_| AdmissionRefusal::Rejected)?,
            );
        }
        Ok(channel)
    }

    async fn observe_character_inventory(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> Option<InventoryItems> {
        if self.move_retry.is_none() {
            return Some(InventoryItems::default());
        }
        let item = |key| ViewItem {
            key,
            appearance_id: 0,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        Some(InventoryItems {
            main_backpack: Some(item(ItemKey::Instance([1; 16]))),
            entries: vec![item(MOVE_SOURCE)],
            equipment: Vec::new(),
        })
    }

    async fn move_loop_item(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        request: LoopMove,
    ) -> LoopMoveResult {
        assert_eq!(request.item, MOVE_SOURCE);
        let attempts = self.move_attempts.get();
        self.move_attempts.set(attempts + 1);
        if attempts == 0 {
            if matches!(self.move_retry, Some(MoveRetry::Receipt)) {
                // The write committed but its receipt read needs a SQL retry.
                self.move_writes.set(self.move_writes.get() + 1);
                crate::gameplay_transport::record_unresolved();
            }
            return LoopMoveResult::Retry;
        }
        self.move_writes.set(self.move_writes.get() + 1);
        LoopMoveResult::Committed
    }

    async fn committed_loop_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> ReceiptOutcome<ItemMoveOutcome> {
        if matches!(self.move_retry, Some(MoveRetry::Receipt)) && self.move_writes.get() != 0 {
            self.move_recovered.set(self.move_recovered.get() + 1);
            return ReceiptOutcome::Committed(ItemMoveOutcome::Moved);
        }
        ReceiptOutcome::not_issued()
    }

    async fn observe_character_equipment(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
        Some(Vec::new())
    }

    async fn observe_container(
        &self,
        _actor: ExactActorRef,
        _fence: Option<CurrentCharacterItemFence>,
        target: ItemKey,
    ) -> Option<ContainerObservation> {
        assert_eq!(
            target,
            ItemKey::BrowseField {
                x: FIELD.x,
                y: FIELD.y,
                floor: FIELD.floor,
            }
        );
        self.browse_reads.set(self.browse_reads.get() + 1);
        if self.refuse_browse.get() {
            return None;
        }
        if self.slow_browse.get() {
            // A valid owner read longer than the existing cadence reproduces the starvation.
            tokio::time::sleep(VISIBILITY_REFRESH * 2).await;
        }
        Some(ContainerObservation::BrowseField {
            position: FIELD,
            entries: Vec::new(),
            lease: None,
        })
    }

    async fn observe_world_map(
        &self,
        _actor: ExactActorRef,
        view: &mut SessionMapView,
        _items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        if view.revision() != 0 {
            if let Some(error) = self.map_failure.take() {
                return Some(Err(error));
            }
            return Some(Ok(None));
        }
        // This fixed map owner serves a valid empty snapshot, then no changes. The test
        // exercises the real admission setup with all browse capability dependencies.
        let payload = encode_world_map_snapshot(&WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [7; 32],
                bundle_digest: [8; 32],
                reset_epoch: 0,
                origin: ActorPosition {
                    x: FIELD.x,
                    y: FIELD.y,
                    floor: FIELD.floor,
                },
                first_visible_floor: 7,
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
}

fn uuid_v7(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

fn admitted(browse: bool) -> TestResult<AdmittedSession> {
    let world_id = WorldId::decode(&uuid_v7(0x33))?;
    let channel_id = ChannelId::decode(&uuid_v7(0x44))?;
    let supported: &[u32] = if browse {
        &[4, 6, 12, 14, 18, 230]
    } else {
        &[6]
    };
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&uuid_v7(0x22))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                supported,
            )
            .ok_or("select fixture capabilities")?,
            ..SessionContinuity::FRESH
        },
        item_fence: None,
    })
}

fn command_frame(id: u64, command_type: u32, payload: &[u8]) -> TestResult<Vec<u8>> {
    Ok(encode_client_command(
        1,
        &ClientCommandValue {
            command_id: id,
            command_type,
            payload,
        },
    )?)
}

async fn execute_ready_frame(
    stream: &mut DuplexStream,
    authority: &SlowOwner,
    session: &mut ServeState,
) -> TestResult {
    let next = poll::next(stream, authority, session).await;
    assert!(
        matches!(next, Next::Frame(Ok(_))),
        "the ready client command must run before a second visibility refresh"
    );
    let input = receive(stream, authority, session, next)
        .await
        .map_err(|_| "receive ready frame")?
        .ok_or("ready frame did not reach dispatch")?;
    command::execute(stream, authority, session, input)
        .await
        .map_err(|_| "dispatch ready frame")?;
    Ok(())
}

async fn scenario(browse: bool) -> TestResult {
    let authority = SlowOwner::default();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut admitted = admitted(browse)?;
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
    // Isolate visibility and input arbitration from the gameplay owner cadence.
    session.serene = None;
    refresh::sounds(&mut server, &authority, &mut session)
        .await
        .map_err(|_| "sound refresh")?;
    assert_eq!(
        authority.sound_reads.get(),
        0,
        "clients without capability 23 never read the sound owner"
    );
    let mut command_id = 1;
    if browse {
        let payload = encode_browse_field_intent(&BrowseFieldIntent::Open { position: FIELD })
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut client,
            &command_frame(command_id, COMMAND_TYPE_BROWSE_FIELD_INTENT, &payload)?,
        )
        .await?;
        execute_ready_frame(&mut server, &authority, &mut session).await?;
        assert_eq!(
            session.container_views.as_ref().map(|v| v.open_views()),
            Some(1)
        );
        command_id += 1;
    }
    let first = poll::next(&mut server, &authority, &mut session).await;
    assert!(matches!(first, Next::Visibility));
    let close = encode_container_view_intent(&ContainerViewIntent::Close { view_id: 15 })
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut client,
        &command_frame(command_id, COMMAND_TYPE_CONTAINER_VIEW_INTENT, &close)?,
    )
    .await?;
    authority.browse_reads.set(0);
    authority.slow_browse.set(browse);
    authority.visibility_delay.set(if browse {
        std::time::Duration::ZERO
    } else {
        VISIBILITY_REFRESH * 2
    });
    let started = tokio::time::Instant::now();
    assert!(
        receive(&mut server, &authority, &mut session, first)
            .await
            .map_err(|_| "slow visibility refresh")?
            .is_none()
    );
    let finished = tokio::time::Instant::now();
    assert!(finished - started >= VISIBILITY_REFRESH * 2);
    if browse {
        assert_eq!(authority.browse_reads.get(), 1);
        execute_ready_frame(&mut server, &authority, &mut session).await?;
        assert_eq!(
            session.container_views.as_ref().map(|v| v.open_views()),
            Some(0)
        );
        assert_eq!(session.admitted.continuity.next_command_id, command_id + 1);
        assert_eq!(authority.browse_reads.get(), 1);
        assert!(matches!(
            poll::next(&mut server, &authority, &mut session).await,
            Next::Visibility
        ));
        assert!(tokio::time::Instant::now() - finished >= VISIBILITY_REFRESH);
    } else {
        execute_ready_frame(&mut server, &authority, &mut session).await?;
        assert_eq!(session.admitted.continuity.next_command_id, command_id + 1);
        // A due refresh still runs after the bounded input turn.
        assert!(matches!(
            poll::next(&mut server, &authority, &mut session).await,
            Next::Visibility
        ));
        assert_eq!(tokio::time::Instant::now(), finished);
    }
    Ok(())
}

fn run(browse: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(scenario(browse))
        })?
        .join()
        .map_err(|_| "visibility scheduler test thread panicked")?
}

#[test]
fn held_item_move_retries_precommit_sql_after_queueing() -> TestResult {
    super::super::poll::tests::run(|| held_item_move_sql_retry(MoveRetry::Precommit))
}

#[test]
fn held_item_move_retries_receipt_sql_after_queueing() -> TestResult {
    super::super::poll::tests::run(|| held_item_move_sql_retry(MoveRetry::Receipt))
}

async fn held_item_move_sql_retry(retry: MoveRetry) -> TestResult {
    let authority = SlowOwner {
        move_retry: Some(retry),
        ..SlowOwner::default()
    };
    let mut admitted = admitted(false)?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6])
            .ok_or("item move capabilities")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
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
    .map_err(|_| "prepare item move")?;
    let source = session
        .item_view
        .as_ref()
        .and_then(|view| view.table().handle(&MOVE_SOURCE))
        .ok_or("move handle")?;
    let payload = encode_item_move_intent(&ItemMoveIntent {
        source,
        destination: ItemMoveDestination::MainBackpack,
    })
    .map_err(|error| format!("{error:?}"))?;
    let frame = command_frame(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?;
    session
        .held
        .push_back((frame, false, tokio::time::Instant::now()));
    tokio::time::advance(crate::gameplay_transport::COMMAND_HOLDER_WINDOW * 2).await;
    let next = poll::next(&mut server, &authority, &mut session).await;
    let input = receive(&mut server, &authority, &mut session, next)
        .await
        .map_err(|_| "dequeue item move")?
        .ok_or("item move input")?;
    let result = command::execute(&mut server, &authority, &mut session, input).await;
    assert_eq!(
        (
            authority.move_attempts.get(),
            authority.move_recovered.get()
        ),
        match retry {
            MoveRetry::Precommit => (2, 0),
            MoveRetry::Receipt => (1, 1),
        },
        "the held move must get its SQL retry"
    );
    result.map_err(|_| "execute item move")?;
    assert_eq!(authority.move_writes.get(), 1);
    assert!(session.buffered.is_none());

    let mut frames = FrameReader::default();
    let mut results = Vec::new();
    while let Some(Next::Frame(frame)) =
        poll::ready_input(&mut client, &mut frames, &mut Default::default(), None).await
    {
        let frame = frame?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
            results.push((
                result.command_id,
                result.status,
                decode_item_move_result(result.payload).map_err(|error| format!("{error:?}"))?,
            ));
        }
    }
    assert_eq!(
        results,
        [(1, CommandStatus::Accepted, ItemMoveOutcome::Moved)]
    );
    Ok(())
}

#[test]
fn periodic_named_visibility_holder_busy_keeps_admitted_peer_live() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = SlowOwner::default();
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[6, oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2],
                    ).ok_or("named visibility capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("fixture actor")?;
                    let mut session = setup::prepare(
                        &mut server, &mut admitted, &authority, IDLE_LIVENESS,
                        actor, observation(),
                        integrity::Integrity::default(),
                    ).await.map_err(|_| "prepare named visibility connection")?;
                    let before = (session.sequence, session.revision);
                    authority.named_refusal.set(Some(AdmissionRefusal::Unavailable));
                    let next = poll::next(&mut server, &authority, &mut session).await;
                    assert!(matches!(next, Next::Visibility));
                    assert!(receive(&mut server, &authority, &mut session, next)
                        .await.map_err(|_| "server closed live peer during a busy name lookup")?.is_none());
                    assert_eq!((session.sequence, session.revision), before);
                    let close = encode_container_view_intent(&ContainerViewIntent::Close { view_id: 15 })
                        .map_err(|error| format!("{error:?}"))?;
                    write_frame(
                        &mut client,
                        &command_frame(1, COMMAND_TYPE_CONTAINER_VIEW_INTENT, &close)?,
                    ).await?;
                    execute_ready_frame(&mut server, &authority, &mut session).await?;
                    assert_eq!(session.admitted.continuity.next_command_id, 2);
                    authority.named_refusal.set(None);
                    assert!(receive(&mut server, &authority, &mut session, Next::Visibility)
                        .await.map_err(|_| "visibility did not recover")?.is_none());
                    authority.named_refusal.set(Some(AdmissionRefusal::Rejected));
                    assert!(matches!(receive(&mut server, &authority, &mut session, Next::Visibility)
                        .await, Err(ServeEnd::Disconnected)));
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "named visibility fixture thread panicked")?
}

#[test]
fn browse_slow_visibility_refresh_dispatches_ready_client_before_next_refresh() -> TestResult {
    run(true)
}

#[test]
fn legacy_slow_visibility_refresh_dispatches_ready_client_before_next_refresh() -> TestResult {
    run(false)
}

#[test]
fn slow_vitals_refresh_services_ready_chat_before_next_vitals() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = SlowOwner::default();
                    authority
                        .vitals_delay
                        .set(SERENE_EVALUATION + std::time::Duration::from_millis(400));
                    let (mut server, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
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
                    // Isolate two ready periodic owners. Delay measures from tick
                    // selection, so completing a slow Serene leaves it due again.
                    session.visibility_refresh = None;
                    let started = tokio::time::Instant::now();
                    session.serene = Some(tokio::time::interval_at(
                        started + SERENE_EVALUATION,
                        SERENE_EVALUATION,
                    ));
                    session.chat_refresh = Some(tokio::time::interval_at(
                        started + CHAT_REFRESH,
                        CHAT_REFRESH,
                    ));
                    for refresh in session
                        .serene
                        .iter_mut()
                        .chain(session.chat_refresh.iter_mut())
                    {
                        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    }
                    tokio::time::advance(SERENE_EVALUATION).await;
                    let first = poll::next(&mut server, &authority, &mut session).await;
                    assert!(matches!(first, Next::Serene));
                    assert!(
                        receive(&mut server, &authority, &mut session, first)
                            .await
                            .map_err(|_| "slow vitals refresh")?
                            .is_none()
                    );
                    assert!(
                        matches!(
                            poll::next(&mut server, &authority, &mut session).await,
                            Next::Chat
                        ),
                        "ready chat must run even when Serene is overdue again"
                    );
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "periodic scheduler test thread panicked")?
}

#[test]
fn fed_sorcerer_publishes_mana_every_five_seconds_after_a_late_tick() -> TestResult {
    use crate::spell::actor_conditions::{eat_food, stage_source_owner_cycle};
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    use oteryn_gameplay_foundation::foundation::condition::TickFacts;
    use oteryn_protocol_oteryn::actor_spell::decode_actor_vitals;
    use oteryn_protocol_oteryn::{decode_state_delta, decode_wire_envelope};
    use oteryn_simulation_determinism::SemanticTimeMicros;
    use std::cell::RefCell;
    use std::time::Duration;
    use tokio::io::AsyncReadExt;
    use tokio::time::{Instant, advance};

    struct FedSorcerer {
        state: RefCell<PlayerSpellState>,
        started: Instant,
    }

    impl FreshAdmissionAuthority for FedSorcerer {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(observation())
        }

        async fn observe_vitals(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<(u64, ActorVitals)> {
            let state = self.state.borrow();
            Some((state.revision(), state.vitals()))
        }

        async fn tick_vitals(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            _: &crate::gameplay_transport::connection::SessionContinuity,
        ) -> Option<(u64, ActorVitals)> {
            let now = SemanticTimeMicros::from_micros(self.started.elapsed().as_micros() as u64);
            let mut state = self.state.borrow_mut();
            let cycle =
                stage_source_owner_cycle(&state, now, Some(TickFacts::default()), None).ok()??;
            *state = cycle.next;
            cycle
                .publish_vitals
                .then(|| (state.revision(), state.vitals()))
        }
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let mut state = PlayerSpellState::new(
                        CharacterCastFacts {
                            vocation: crate::spell::Vocation::Sorcerer,
                            level: 15,
                            max_health: 220,
                            max_mana: 300,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        0,
                        0,
                    )
                    .ok_or("Sorcerer state")?;
                    state
                        .make_playable(SemanticTimeMicros::from_micros(0))
                        .map_err(|_| "playable actor")?;
                    state.restore_saved_vitals(220, 292);
                    eat_food(&mut state, 180, 0).map_err(|_| "eat meat")?;
                    let authority = FedSorcerer {
                        state: RefCell::new(state),
                        started: Instant::now(),
                    };
                    let mut admitted = admitted(false)?;
                    let (mut snapshot_stream, _snapshot_peer) = tokio::io::duplex(1 << 20);
                    let actor = admitted.runtime_actor.ok_or("fixture actor")?;
                    let mut session = setup::prepare(
                        &mut snapshot_stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "prepare connection")?;
                    let (mut server, mut client) = tokio::io::duplex(1 << 16);
                    let mut published = Vec::new();
                    let mut last_mana = 292;
                    // One refresh reaches the owner late, then sampling returns to its usual phase.
                    for ms in [1000, 2000, 3000, 4132, 5000, 6000, 7000, 8000, 9000, 10000] {
                        advance(Duration::from_millis(ms) - authority.started.elapsed()).await;
                        let before = session.admitted.continuity.vitals_revision;
                        refresh::serene(&mut server, &authority, &mut session)
                            .await
                            .map_err(|_| "vitals refresh")?;
                        if session.admitted.continuity.vitals_revision != before {
                            let mut frame = vec![0; client.read_u32().await? as usize];
                            client.read_exact(&mut frame).await?;
                            let delta =
                                decode_state_delta(decode_wire_envelope(&frame)?.payload())?;
                            assert_eq!(delta.domain_id, STATE_DOMAIN_ACTOR_VITALS);
                            let mana = decode_actor_vitals(delta.payload)
                                .map_err(|_| "vitals delta")?
                                .mana;
                            if mana != last_mana {
                                published.push((authority.started.elapsed().as_millis(), mana));
                                last_mana = mana;
                            }
                        }
                    }
                    // Fed mana completes every five owner seconds (soc-069, #3573).
                    assert_eq!(published, [(5000, 294), (10000, 296)]);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "mana cadence test thread panicked")?
}

#[test]
fn slow_refresh_answers_probes_and_dispatches_client_input() -> TestResult {
    slow_refresh_session(std::time::Duration::from_millis(650))
}

#[test]
fn refresh_longer_than_probe_interval_keeps_answering_client_in_control() -> TestResult {
    slow_refresh_session(IDLE_LIVENESS.interval + std::time::Duration::from_millis(650))
}

// Unlike pre-buffered, one-command PG connections, the peer stays connected
// across six production liveness intervals while the refresh remains due.
fn slow_refresh_session(delay: std::time::Duration) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = SlowOwner::default();
                    authority.visibility_delay.set(delay);
                    let started = tokio::time::Instant::now();
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let served = async {
                        let end = serve_admitted_actor(
                            &mut server,
                            admitted(false)?,
                            &authority,
                            IDLE_LIVENESS,
                            None,
                        )
                        .await;
                        drop(server);
                        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(end)
                    };
                    let peer = async {
                        let mut frames = FrameReader::default();
                        let mut probes = 0;
                        let mut result_seen = false;
                        while probes < 6 || !result_seen {
                            let bytes = frames.next(&mut client).await?;
                            let envelope = decode_wire_envelope(&bytes)?;
                            match envelope.message_type() {
                                MessageType::LivenessProbe => {
                                    let id = oteryn_protocol_oteryn::decode_liveness_probe(
                                        envelope.payload(),
                                    )?;
                                    probes += 1;
                                    let ack =
                                        oteryn_protocol_oteryn::encode_liveness_ack(1, id, 0)?;
                                    write_frame(&mut client, &ack).await?;
                                    if probes == 1 {
                                        let payload = encode_container_view_intent(
                                            &ContainerViewIntent::Close { view_id: 15 },
                                        )
                                        .map_err(|e| format!("{e:?}"))?;
                                        write_frame(
                                            &mut client,
                                            &command_frame(
                                                1,
                                                COMMAND_TYPE_CONTAINER_VIEW_INTENT,
                                                &payload,
                                            )?,
                                        )
                                        .await?;
                                    }
                                }
                                MessageType::CommandResult => result_seen = true,
                                _ => {}
                            }
                        }
                        drop(client);
                        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                    };
                    let (mut served, mut peer) = (std::pin::pin!(served), std::pin::pin!(peer));
                    let (mut end, mut peer_done) = (None, None);
                    std::future::poll_fn(|cx| {
                        if end.is_none()
                            && let std::task::Poll::Ready(value) = served.as_mut().poll(cx)
                        {
                            end = Some(value);
                        }
                        if peer_done.is_none()
                            && let std::task::Poll::Ready(value) = peer.as_mut().poll(cx)
                        {
                            peer_done = Some(value);
                        }
                        if end.is_some() && peer_done.is_some() {
                            std::task::Poll::Ready(())
                        } else {
                            std::task::Poll::Pending
                        }
                    })
                    .await;
                    let end = end.ok_or("server incomplete")??;
                    assert!(
                        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                        "answering client lost control"
                    );
                    peer_done.ok_or("peer incomplete")??;
                    eprintln!(
                        "slow_refresh delay_ms={} session_ms={}",
                        delay.as_millis(),
                        started.elapsed().as_millis()
                    );
                    assert!(started.elapsed() >= IDLE_LIVENESS.interval * 6);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "slow refresh test thread panicked")?
}

#[test]
fn background_visibility_refusal_keeps_container_open_and_retries_next_tick() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let authority = SlowOwner::default();
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(true)?;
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
                    let payload =
                        encode_browse_field_intent(&BrowseFieldIntent::Open { position: FIELD })
                            .map_err(|error| format!("{error:?}"))?;
                    write_frame(
                        &mut client,
                        &command_frame(1, COMMAND_TYPE_BROWSE_FIELD_INTENT, &payload)?,
                    )
                    .await?;
                    execute_ready_frame(&mut server, &authority, &mut session).await?;
                    let revision = session
                        .item_view
                        .as_ref()
                        .ok_or("item view")?
                        .continuity()
                        .views_revision;
                    authority.browse_reads.set(0);
                    authority.refuse_browse.set(true);
                    for refused in [true, false] {
                        authority.refuse_browse.set(refused);
                        crate::durability::DurabilityRoot::with_background_holder(receive(
                            &mut server,
                            &authority,
                            &mut session,
                            Next::Visibility,
                        ))
                        .await
                        .map_err(|_| "visibility refresh")?;
                        assert_eq!(
                            session.container_views.as_ref().map(|v| v.open_views()),
                            Some(1),
                            "a refused observation must keep the container open"
                        );
                        assert_eq!(
                            session
                                .item_view
                                .as_ref()
                                .ok_or("item view")?
                                .continuity()
                                .views_revision,
                            revision
                        );
                    }
                    assert_eq!(
                        authority.browse_reads.get(),
                        2,
                        "next tick retries observation"
                    );
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "visibility refusal test thread panicked")?
}

#[path = "combat_visibility_tests.rs"]
mod combat_visibility_tests;

#[path = "background_regression_tests.rs"]
mod background_regression_tests;

#[test]
fn activity_successor_rejects_already_queued_old_move_before_counter() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let authority = SlowOwner::default();
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let old = admitted(false)?;
                    let payload = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                        StepDirection::East,
                    );
                    // The non-initiator already sent this source-session command before
                    // another participant's transfer installed the new session.
                    let old_frame = command_frame(1, 1, &payload)?;
                    write_frame(&mut client, &old_frame).await?;
                    let mut successor = old;
                    successor.game_session_id = GameSessionId::decode(&uuid_v7(0x23))?;
                    let actor = successor.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut server,
                        &mut successor,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "successor setup")?;
                    session.require_session_binding = true;
                    assert!(
                        !receive_ready_session_frame(&mut server, &authority, &mut session).await?,
                        "late old frame must be filtered before any command/replacement peek"
                    );
                    assert_eq!(
                        session.commands.next_command_id(),
                        1,
                        "old bytes must not consume successor command1"
                    );
                    assert_eq!(
                        authority.step_calls.get(),
                        0,
                        "old bytes must not reach the destination owner"
                    );
                    let value = ClientCommandValue {
                        command_id: 1,
                        command_type: 1,
                        payload: &payload,
                    };
                    let stale_bound = oteryn_protocol_oteryn::encode_client_command_for_session(
                        1,
                        &value,
                        old.game_session_id.as_bytes(),
                    )?;
                    write_frame(&mut client, &stale_bound).await?;
                    assert!(
                        !receive_ready_session_frame(&mut server, &authority, &mut session).await?,
                        "a command explicitly bound to the source session is equally stale"
                    );
                    assert_eq!(session.commands.next_command_id(), 1);
                    assert_eq!(authority.step_calls.get(), 0);
                    // Direct dispatch must independently reject a previously held frame.
                    command::execute(
                        &mut server,
                        &authority,
                        &mut session,
                        Input {
                            frame: old_frame,
                            arrived_while_buffered: false,
                            deadline: tokio::time::Instant::now()
                                + std::time::Duration::from_secs(30),
                            holder_waiter: None,
                            park: None,
                            write: crate::gameplay_transport::WriteState::not_issued(),
                            buffered_original: false,
                            admission: None,
                            received_at: tokio::time::Instant::now(),
                            dispatched_at: tokio::time::Instant::now(),
                        },
                    )
                    .await
                    .map_err(|_| "direct stale dispatch")?;
                    assert_eq!(session.commands.next_command_id(), 1);
                    assert_eq!(authority.step_calls.get(), 0);
                    let current = oteryn_protocol_oteryn::encode_client_command_for_session(
                        1,
                        &value,
                        successor.game_session_id.as_bytes(),
                    )?;
                    write_frame(&mut client, &current).await?;
                    assert!(
                        receive_ready_session_frame(&mut server, &authority, &mut session).await?
                    );
                    assert_eq!(
                        session.commands.next_command_id(),
                        2,
                        "current bound command1 must execute"
                    );
                    assert_eq!(authority.step_calls.get(), 1);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "activity command fence test panicked")?
}

async fn receive_ready_session_frame(
    stream: &mut DuplexStream,
    authority: &SlowOwner,
    session: &mut ServeState,
) -> TestResult<bool> {
    let next = poll::next(stream, authority, session).await;
    assert!(
        matches!(next, Next::Frame(Ok(_))),
        "actual queued client frame"
    );
    let Some(input) = receive(stream, authority, session, next)
        .await
        .map_err(|_| "session-bound receive")?
    else {
        return Ok(false);
    };
    command::execute(stream, authority, session, input)
        .await
        .map_err(|_| "session-bound dispatch")?;
    Ok(true)
}

/// Actual serve loop and domain99 publication, with a trusted authority double.
/// This tests transport fencing, not SQL admission or a source encounter grant.
#[test]
fn activity_noninitiator_serve_barrier_fences_two_already_queued_frames() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let authority = SlowOwner::default();
                    let mut source = admitted(false)?;
                    source.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[
                            6,
                            oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
                        ],
                    )
                    .ok_or("activity capability")?;
                    let mut destination = source;
                    destination.game_session_id = GameSessionId::decode(&uuid_v7(0x23))?;
                    authority.pending_successor.set(Some(destination));
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let east = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                        StepDirection::East,
                    );
                    let old = command_frame(1, 1, &east)?;
                    // First packet is read before the non-initiator's barrier is noticed;
                    // the second remains unread in the socket until after new setup.
                    write_frame(&mut client, &old).await?;
                    write_frame(&mut client, &old).await?;
                    let serving = Box::pin(serve_admitted_actor(
                        &mut server,
                        source,
                        &authority,
                        IDLE_LIVENESS,
                        None,
                    ));
                    let driving = async move {
                        let mut commits = 0;
                        for _ in 0..64 {
                            let frame = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                read_frame(&mut client),
                            )
                            .await??;
                            let envelope = decode_wire_envelope(&frame)?;
                            if envelope.message_type() == MessageType::SnapshotCommit {
                                commits += 1;
                            }
                            if commits == 3 {
                                break;
                            }
                        }
                        assert_eq!(
                            commits, 3,
                            "source initial, actual domain99 barrier, destination initial"
                        );
                        let west = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                            StepDirection::West,
                        );
                        let current = oteryn_protocol_oteryn::encode_client_command_for_session(
                            1,
                            &ClientCommandValue {
                                command_id: 1,
                                command_type: 1,
                                payload: &west,
                            },
                            destination.game_session_id.as_bytes(),
                        )?;
                        write_frame(&mut client, &current).await?;
                        let mut result = false;
                        for _ in 0..64 {
                            let frame = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                read_frame(&mut client),
                            )
                            .await??;
                            let envelope = decode_wire_envelope(&frame)?;
                            if envelope.message_type() == MessageType::CommandResult {
                                assert_eq!(
                                    oteryn_protocol_oteryn::decode_command_result(
                                        envelope.payload()
                                    )?
                                    .command_id,
                                    1
                                );
                                result = true;
                                break;
                            }
                        }
                        assert!(result, "fresh bound command1 receives its own result");
                        tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                    };
                    // This crate intentionally does not enable Tokio macros.
                    // Poll both real socket peers until each completed once.
                    let mut serving = std::pin::pin!(serving);
                    let mut driving = std::pin::pin!(driving);
                    let mut served = false;
                    let mut driven = None;
                    std::future::poll_fn(|cx| {
                        if !served && std::future::Future::poll(serving.as_mut(), cx).is_ready() {
                            served = true;
                        }
                        if driven.is_none()
                            && let std::task::Poll::Ready(result) =
                                std::future::Future::poll(driving.as_mut(), cx)
                        {
                            driven = Some(result);
                        }
                        if served && let Some(result) = driven.take() {
                            return std::task::Poll::Ready(result);
                        }
                        std::task::Poll::Pending
                    })
                    .await?;
                    assert_eq!(authority.step_calls.get(), 1);
                    assert_eq!(
                        authority.last_step.get(),
                        Some(StepDirection::West),
                        "only new-session input reaches owner"
                    );
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "serve barrier test panicked")?
}

#[path = "inbound/native_idle_cues_tests.rs"]
mod native_idle_cues_tests;

#[test]
fn command_disconnect_logs_one_source_per_failure() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            for (sequence_exhausted, source, error) in [
                (false, "cooldowns.write_batch.write_frame", "BrokenPipe"),
                (true, "command.execute.result_sequence", "none"),
            ] {
                let authority = SlowOwner::default();
                let (mut server, client) = tokio::io::duplex(1 << 20);
                let mut admitted = admitted(false)?;
                // Select the query so it reaches result publication, not the unselected refusal.
                let query = oteryn_protocol_oteryn::cyclopedia::COMMAND_TYPE_CYCLOPEDIA_QUERY;
                let mut supported = vec![6];
                supported.extend(
                    oteryn_protocol_oteryn::capability_tables::GATED
                        .iter()
                        .filter(|(_, commands, _)| commands.contains(&query))
                        .map(|&(id, _, _)| id),
                );
                supported.sort_unstable();
                let offered: Vec<_> = supported
                    .iter()
                    .map(
                        |&id| crate::gameplay_transport::capabilities::OfferedCapability {
                            id,
                            requires: &[],
                        },
                    )
                    .collect();
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(&offered, &supported)
                        .ok_or("select query capabilities")?;
                assert!(
                    admitted
                        .continuity
                        .selected_capabilities
                        .command_selected(query)
                );
                let actor = admitted.runtime_actor.ok_or("fixture actor")?;
                let mut session = runtime
                    .block_on(setup::prepare(
                        &mut server,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    ))
                    .map_err(|_| "prepare connection")?;
                if sequence_exhausted {
                    // Ingress still sees the valid pre-dispatch sequence. Result allocation
                    // reads the continuity sequence after refreshing cooldowns.
                    session.admitted.continuity.server_sequence = u64::MAX;
                } else {
                    drop(client);
                }
                let input = Input {
                    frame: command_frame(
                        1,
                        oteryn_protocol_oteryn::cyclopedia::COMMAND_TYPE_CYCLOPEDIA_QUERY,
                        &[],
                    )?,
                    arrived_while_buffered: false,
                    buffered_original: false,
                    admission: None,
                    received_at: tokio::time::Instant::now(),
                    dispatched_at: tokio::time::Instant::now(),
                    deadline: tokio::time::Instant::now() + std::time::Duration::from_secs(30),
                    holder_waiter: None,
                    park: None,
                    write: crate::gameplay_transport::WriteState::not_issued(),
                };
                let lines = oteryn_error_codes::capture(|| {
                    assert!(matches!(
                        runtime.block_on(command::execute(
                            &mut server,
                            &authority,
                            &mut session,
                            input,
                        )),
                        Err(ServeEnd::Disconnected)
                    ));
                });
                let disconnects = lines
                    .iter()
                    .filter(|line| line.contains("event=serve_disconnect "))
                    .collect::<Vec<_>>();
                assert_eq!(disconnects.len(), 1, "{source}: {lines:?}");
                let line = disconnects[0];
                assert!(line.contains(&format!("source={source} ")), "{line}");
                assert!(line.contains("command_id=1 "), "{line}");
                assert!(line.contains(" elapsed_ms="), "{line}");
                assert!(line.ends_with(&format!("error={error}")), "{line}");
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "command disconnect test panicked")?
}

#[test]
fn reconnect_acceptance_replay_closes_after_partial_frame_timeout() -> TestResult {
    use super::super::fast_reconnect_exchange::{Confirmation, retain_acceptance};
    use super::super::join_recovery::{JOIN_RECOVERY, JoinRecovery};
    use tokio::io::AsyncReadExt;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(JOIN_RECOVERY.scope(JoinRecovery::default(), async {
                    tokio::time::pause();
                    let authority = SlowOwner::default();
                    let mut admitted = admitted(false)?;
                    let actor = admitted.runtime_actor.ok_or("test actor")?;
                    let (mut setup_stream, _setup_peer) = tokio::io::duplex(1 << 20);
                    let mut session = setup::prepare(
                        &mut setup_stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "test setup")?;
                    let echo = oteryn_protocol_oteryn::recovery::encode_client_resume(
                        &oteryn_protocol_oteryn::recovery::ClientResumeValue {
                            game_session_id: admitted.game_session_id,
                            reconnect_material: b"test successor",
                            last_applied_server_sequence: 0,
                            schema_revision: 1,
                            client_build_id: "replay-fixture",
                            supported_capabilities: &[],
                        },
                    )?;
                    retain_acceptance(
                        Confirmation {
                            material: Vec::new(),
                            digest: crate::gameplay_transport::game_reconnect_key::digest(&echo),
                        },
                        admitted,
                        vec![1; 32],
                    );
                    let (mut server, mut peer) = tokio::io::duplex(2);
                    let result = inbound::receive(
                        &mut server,
                        &authority,
                        &mut session,
                        Next::Frame(Ok(echo)),
                    )
                    .await;
                    assert!(matches!(result, Err(ServeEnd::Disconnected)));
                    drop(server);
                    let mut partial = Vec::new();
                    peer.read_to_end(&mut partial).await?;
                    assert_eq!(partial, [0, 0], "only the first two length bytes fit");
                    Ok(())
                }))
        })?
        .join()
        .map_err(|_| "replay timeout test thread panicked")?
}
