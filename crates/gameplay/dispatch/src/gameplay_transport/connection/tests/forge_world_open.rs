use super::*;
use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLane;
use crate::foundation::{ChannelRuntimeV1, MovementPositionSnapshot, NodeId};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::forge_world_open::{inspect_tile, reachable_tile, stack_projection};
use crate::gameplay_transport::item_view::ViewItem;
use crate::gameplay_transport::session_ingress::SessionCommands;
use crate::gameplay_transport::{AutoWalkRoute, AutoWalkTarget, loop_move::LoopGroundCache};
use crate::map::{
    overlay::TilePos,
    view::{ComposedEntry, ComposedTile, EntryFacts, EntrySource},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, decode_command_result, encode_client_command,
    forge_world_open::{
        CAPABILITY_FORGE_WORLD_OPEN_V1, COMMAND_TYPE_FORGE_WORLD_OPEN, Request, Status,
    },
    item_forge::CAPABILITY_ITEM_FORGE_V1,
    item_view::EquipmentSlot,
    target_move::{
        CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
        encode_target_move_intent,
    },
    world_map::MapDefinition,
    world_spatial::{ActorPosition, CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition},
};
use std::num::NonZeroU32;
use std::sync::Arc;

const FORGE: u16 = 37122;
const CHEST: u16 = 2472;
const FORGE_POS: TilePos = TilePos {
    x: 101,
    y: 101,
    floor: -7,
};
const FULL: &[u32] = &[
    4,
    6,
    12,
    14,
    CAPABILITY_ITEM_FORGE_V1,
    CAPABILITY_FORGE_WORLD_OPEN_V1,
];

struct ForgeAuthority {
    at: ActorPosition,
    tiles: [ComposedTile; 3],
    holder_busy: bool,
    commands: SessionCommands,
    input_calls: Cell<usize>,
    bank_command: Cell<Option<u64>>,
    calls: Cell<usize>,
    training_calls: Cell<usize>,
    walk: Option<WalkProbe>,
}

struct WalkProbe {
    position: MovementPositionSnapshot,
    steps: Cell<usize>,
}

impl FreshAdmissionAuthority for ForgeAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn enter_input(&self, _: GameSessionId) -> Option<InputPermit<'_>> {
        self.input_calls.set(self.input_calls.get() + 1);
        Some(InputPermit::ungated())
    }

    async fn resume_npc_bank(
        &self,
        _: ExactActorRef,
        command: UseCommand,
    ) -> Option<NpcTalkOutcome> {
        assert_eq!(self.bank_command.replace(Some(command.command_id)), None);
        None
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            actor_position: self.at,
            ..at(0)
        })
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
    ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
        Some(Vec::new())
    }

    async fn house_transfer_input(&self, _: AdmittedSession) -> Result<(), DurabilityError> {
        if self.holder_busy {
            return Err(DurabilityError::RootUnavailable);
        }
        Ok(())
    }

    async fn forge_world_open(&self, _: AdmittedSession, request: Request) -> Option<Status> {
        self.calls.set(self.calls.get() + 1);
        Some(match reachable_tile(self.at, request) {
            Ok(pos) => inspect_tile(self.tiles.iter().find(|tile| tile.pos == pos), request),
            Err(status) => status,
        })
    }

    async fn item_walk_route(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: AutoWalkTarget,
    ) -> Result<Option<AutoWalkRoute>, ()> {
        Ok(self.walk.as_ref().map(|walk| AutoWalkRoute {
            deferred: false,
            follow: None,
            expected: walk.position,
            steps: [StepDirection::East].into(),
        }))
    }

    async fn item_walk_valid(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        expected: MovementPositionSnapshot,
    ) -> bool {
        self.walk
            .as_ref()
            .is_some_and(|walk| walk.position == expected)
    }

    async fn item_walk_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: MovementPositionSnapshot,
        _: StepDirection,
        _: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<std::time::Duration>,
        Option<MovementPositionSnapshot>,
    ) {
        let mut outcome = StepOutcome::rejected();
        if let Some(walk) = &self.walk {
            walk.steps.set(walk.steps.get() + 1);
            outcome.disposition = StepDisposition::Moved;
        }
        (outcome, None, None)
    }

    async fn training_activity(&self, _: AdmittedSession, _: u32) -> bool {
        self.training_calls.set(self.training_calls.get() + 1);
        true
    }
}

fn tile(pos: TilePos) -> Result<ComposedTile, Box<dyn Error>> {
    let entries = [CHEST, FORGE]
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let ordinal = u8::try_from(index)?;
            Ok(ComposedEntry {
                source: EntrySource::Base {
                    ordinal,
                    placement_key: crate::map::view::placement_key(pos, ordinal)
                        .ok_or("test placement key")?,
                    movable: false,
                    openable_source: false,
                },
                facts: EntryFacts {
                    definition: MapDefinition::Item(
                        NonZeroU32::new(u32::from(item)).ok_or("test item definition")?,
                    ),
                    terrain_kind: None,
                    appearance_id: item,
                    blocks_projectile: false,
                    pickupable: false,
                    bound: false,
                    count: 1,
                    sub_type: 0,
                },
            })
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    Ok(ComposedTile {
        pos,
        entries,
        ground_speed: 0,
    })
}

fn payload(pos: TilePos, stack_index: u8, item_type_id: u16) -> Result<[u8; 8], Box<dyn Error>> {
    let [x_lo, x_hi] = pos.x.to_le_bytes();
    let [y_lo, y_hi] = pos.y.to_le_bytes();
    let [item_lo, item_hi] = item_type_id.to_le_bytes();
    Ok([
        x_lo,
        x_hi,
        y_lo,
        y_hi,
        u8::try_from(-i16::from(pos.floor))?,
        stack_index,
        item_lo,
        item_hi,
    ])
}

#[test]
fn forge_world_open_real_dispatch() -> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let other_floor = TilePos {
                    floor: FORGE_POS.floor + 1,
                    ..FORGE_POS
                };
                let valid = payload(FORGE_POS, 1, FORGE)?;
                let chest = payload(FORGE_POS, 0, CHEST)?;
                let forged_index = payload(FORGE_POS, 0, FORGE)?;
                let farther = TilePos {
                    x: FORGE_POS.x + 1,
                    ..FORGE_POS
                };
                let distance_two = payload(farther, 1, FORGE)?;
                let wrong_floor = payload(other_floor, 1, FORGE)?;
                for (supported, payload, busy, expected, calls) in [
                    (FULL, &valid[..], false, Some(0), 1),
                    (FULL, &chest[..], false, Some(1), 1),
                    (FULL, &forged_index[..], false, Some(1), 1),
                    (FULL, &distance_two[..], false, Some(2), 1),
                    (FULL, &wrong_floor[..], false, Some(2), 1),
                    (FULL, &valid[..], true, Some(3), 0),
                    (&FULL[..5], &valid[..], false, Some(4), 0),
                    (&FULL[..5], &valid[..7], false, Some(4), 0),
                    (
                        &[4, 6, 12, 14, CAPABILITY_FORGE_WORLD_OPEN_V1],
                        &valid[..],
                        false,
                        Some(4),
                        0,
                    ),
                    (FULL, &valid[..7], false, None, 0),
                ] {
                    let authority = ForgeAuthority {
                        at: ActorPosition {
                            x: 100,
                            y: 100,
                            floor: 7,
                        },
                        tiles: [tile(FORGE_POS)?, tile(other_floor)?, tile(farther)?],
                        holder_busy: busy,
                        commands: SessionCommands::default(),
                        input_calls: Cell::new(0),
                        bank_command: Cell::new(None),
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
                        walk: None,
                    };
                    let mut admitted = positioned()?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
                            .ok_or("forge capabilities")?;
                    let frame = encode_client_command(
                        admitted.continuity.connection_generation,
                        &ClientCommandValue {
                            command_type: COMMAND_TYPE_FORGE_WORLD_OPEN,
                            command_id: 1,
                            payload,
                        },
                    )?;
                    let (end, frames) = drive_session(&authority, admitted, &[frame]).await?;
                    let mut results = frames
                        .iter()
                        .filter_map(|frame| decode_wire_envelope(frame).ok())
                        .filter(|envelope| envelope.message_type() == MessageType::CommandResult);
                    let result = decode_command_result(
                        results
                            .next()
                            .ok_or_else(|| {
                                format!("missing Forge result for {supported:?}: {end:?}")
                            })?
                            .payload(),
                    )?;
                    assert_eq!(result.command_id, 1);
                    if let Some(status) = expected {
                        assert_eq!(
                            (result.status, result.payload),
                            (CommandStatus::Accepted, &[status][..])
                        );
                    } else {
                        assert_eq!(
                            (result.status, result.payload),
                            (CommandStatus::Rejected, &[][..])
                        );
                    }
                    assert!(results.next().is_none());
                    assert_eq!(authority.calls.get(), calls);
                    // Exercise training must only see a valid Forge command that reaches dispatch.
                    assert_eq!(authority.training_calls.get(), calls, "payload {payload:?}");
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "forge dispatch thread")??;
    Ok(())
}

#[test]
fn forge_world_open_resume_rejects_malformed_before_gameplay()
-> Result<(), Box<dyn Error + Send + Sync>> {
    resumed_forge(FULL, false, CommandStatus::Rejected, &[])
}

#[test]
fn forge_world_open_resume_replies_unavailable_with_either_capability_missing()
-> Result<(), Box<dyn Error + Send + Sync>> {
    resumed_unavailable_forge(false)
}

#[test]
fn forge_world_open_resume_replies_unavailable_for_well_formed_request()
-> Result<(), Box<dyn Error + Send + Sync>> {
    resumed_unavailable_forge(true)
}

fn resumed_unavailable_forge(well_formed: bool) -> Result<(), Box<dyn Error + Send + Sync>> {
    for supported in [
        &FULL[..4],
        &FULL[..5],
        &[4, 6, 12, 14, CAPABILITY_FORGE_WORLD_OPEN_V1],
    ] {
        resumed_forge(
            supported,
            well_formed,
            CommandStatus::Accepted,
            &Status::Unavailable.encode(),
        )?;
    }
    Ok(())
}

fn resumed_forge(
    supported: &'static [u32],
    well_formed: bool,
    status: CommandStatus,
    expected_payload: &[u8],
) -> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(scope, || {
                run(async {
                    let authority = ForgeAuthority {
                        at: ActorPosition {
                            x: 100,
                            y: 100,
                            floor: 7,
                        },
                        tiles: [tile(FORGE_POS)?, tile(FORGE_POS)?, tile(FORGE_POS)?],
                        holder_busy: false,
                        commands: SessionCommands::default(),
                        input_calls: Cell::new(0),
                        bank_command: Cell::new(None),
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
                        walk: None,
                    };
                    let mut admitted = resumed_positioned()?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
                            .ok_or("forge capabilities")?;
                    let generation = admitted.continuity.connection_generation;
                    let command_id = admitted.continuity.next_command_id;
                    let valid = payload(FORGE_POS, 1, FORGE)?;
                    let command = |payload| {
                        encode_client_command(
                            generation,
                            &ClientCommandValue {
                                command_type: COMMAND_TYPE_FORGE_WORLD_OPEN,
                                command_id,
                                payload,
                            },
                        )
                    };
                    let first = if well_formed { &valid[..] } else { &valid[..7] };
                    // Both retries must replay the refusal regardless of the replacement bytes.
                    let (end, frames) = drive_session(
                        &authority,
                        admitted,
                        &[command(first)?, command(&[])?, command(&valid)?],
                    )
                    .await?;
                    let mut results = frames
                        .iter()
                        .filter_map(|frame| decode_wire_envelope(frame).ok())
                        .filter(|envelope| envelope.message_type() == MessageType::CommandResult);
                    for expected_status in [
                        status,
                        CommandStatus::DuplicateReplay,
                        CommandStatus::DuplicateReplay,
                    ] {
                        let result = decode_command_result(
                            results
                                .next()
                                .ok_or_else(|| {
                                    format!("missing {expected_status:?} result: {end:?}")
                                })?
                                .payload(),
                        )?;
                        assert_eq!(
                            (result.command_id, result.status, result.payload),
                            (command_id, expected_status, expected_payload),
                        );
                    }
                    assert!(results.next().is_none());
                    assert_eq!(authority.input_calls.get(), 1);
                    assert_eq!(authority.bank_command.get(), Some(command_id));
                    assert_eq!(authority.training_calls.get(), 0);
                    assert_eq!(authority.calls.get(), 0);
                    assert!(matches!(
                        end,
                        ConnectionEnd::AdmittedThenDisconnected(ended)
                            if ended.continuity.next_command_id == command_id + 1
                                && authority.commands.resumable(&ended)
                    ));
                    Ok(())
                })
                .map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "resumed forge dispatch thread")?
            .map_err(Into::into)
    })
}

fn channel_runtime(admitted: AdmittedSession) -> Result<ChannelRuntimeV1, Box<dyn Error>> {
    ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        NodeId::decode(admitted.world_id.as_bytes())?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        crate::content::channel_content_pin::ChannelContentPin::test(admitted.world_id),
    )
    .map_err(|error| format!("{error:?}").into())
}

#[test]
fn forge_world_open_cancels_target_walk() -> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                tokio::time::pause();
                for (valid, expected_steps) in [(false, 1), (true, 0)] {
                    let mut admitted = positioned()?;
                    let mut supported = FULL.to_vec();
                    supported.extend([CAPABILITY_PACED_MOVEMENT_V1, 31, CAPABILITY_TARGET_MOVE_V1]);
                    supported.sort_unstable();
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
                            .ok_or("Forge and target walk capabilities")?;
                    assert!(
                        admitted
                            .continuity
                            .selected_capabilities
                            .command_selected(COMMAND_TYPE_TARGET_MOVE_INTENT),
                        "target walk command must be negotiated before sending it"
                    );

                    let mut runtime = channel_runtime(admitted)?;
                    let reservation = runtime
                        .reserve_fresh_session(admitted.game_session_id)
                        .map_err(|error| format!("{error:?}"))?;
                    let actor = runtime
                        .commit_fresh_session(reservation)
                        .map_err(|error| format!("{error:?}"))?;
                    runtime
                        .initialize_first_entry_position(actor)
                        .map_err(|error| format!("{error:?}"))?;
                    let position = runtime
                        .borrow_movement_position()
                        .read(actor)
                        .map_err(|error| format!("{error:?}"))?;

                    let at = ActorPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    };
                    let authority = ForgeAuthority {
                        at,
                        tiles: [tile(FORGE_POS)?, tile(FORGE_POS)?, tile(FORGE_POS)?],
                        holder_busy: false,
                        commands: SessionCommands::default(),
                        input_calls: Cell::new(0),
                        bank_command: Cell::new(None),
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
                        walk: Some(WalkProbe {
                            position,
                            steps: Cell::new(0),
                        }),
                    };
                    let walk = encode_target_move_intent(TargetMoveIntent::Walk(ActorPosition {
                        x: at.x + 5,
                        ..at
                    }))
                    .map_err(|error| format!("{error:?}"))?;
                    let forge = payload(FORGE_POS, 1, FORGE)?;
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    for (command_id, command_type, payload) in [
                        (1, COMMAND_TYPE_TARGET_MOVE_INTENT, walk.as_slice()),
                        (
                            2,
                            COMMAND_TYPE_FORGE_WORLD_OPEN,
                            &forge[..if valid { 8 } else { 7 }],
                        ),
                    ] {
                        let frame = encode_client_command(
                            admitted.continuity.connection_generation,
                            &ClientCommandValue {
                                command_type,
                                command_id,
                                payload,
                            },
                        )?;
                        client.write_all(&framed(&frame)).await?;
                    }

                    // Keep the peer open through the liveness window so a leftover route
                    // reaches its due tick. The malformed case proves the route can step.
                    let mut output = Vec::new();
                    let (_, read) = tokio::join!(
                        async {
                            let end = serve_admitted(&mut server, admitted, &authority, FAST).await;
                            drop(server);
                            end
                        },
                        client.read_to_end(&mut output),
                    );
                    read?;
                    let mut cursor = output.as_slice();
                    let mut results = Vec::new();
                    while !cursor.is_empty() {
                        let length = u32::from_be_bytes(cursor[..4].try_into()?) as usize;
                        let envelope = decode_wire_envelope(&cursor[4..4 + length])?;
                        if envelope.message_type() == MessageType::CommandResult {
                            results.push(decode_command_result(envelope.payload())?);
                        }
                        cursor = &cursor[4 + length..];
                    }
                    assert_eq!(results.len(), 2);
                    assert_eq!(
                        (results[0].command_id, results[0].status, results[0].payload),
                        (1, CommandStatus::Accepted, &[8, 1][..])
                    );
                    let opened = Status::Opened.encode();
                    let expected = if valid {
                        (2, CommandStatus::Accepted, opened.as_slice())
                    } else {
                        (2, CommandStatus::Rejected, &[][..])
                    };
                    assert_eq!(
                        (results[1].command_id, results[1].status, results[1].payload),
                        expected
                    );
                    assert_eq!(
                        authority.walk.as_ref().ok_or("walk probe")?.steps.get(),
                        expected_steps
                    );
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Forge target walk thread")??;
    Ok(())
}

#[test]
fn forge_world_open_lookup_returns_busy_without_running_recovery()
-> Result<(), Box<dyn Error + Send + Sync>> {
    // Keep the composed entry on the synchronous projection path. A writer
    // permit resolves unrelated parked work even when the Ground cache is empty.
    let source = include_str!("../../forge_world_open.rs");
    assert!(!source.contains("spell_lane_permit("));
    assert!(!source.contains("loop_ground("));

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let admitted = positioned()?;
                let runtime = channel_runtime(admitted)?;
                let (bytes, pins) = crate::map::boot::tests::bundle();
                let base = Arc::new(
                    crate::map::load(&bytes, &pins).map_err(|error| format!("{error:?}"))?,
                );
                let cache = LoopGroundCache::default();
                let lane = SpellLane::new(admitted.world_id, admitted.channel_id);
                let lookup = || stack_projection(&lane, &runtime, &cache, &base);

                assert!(matches!(lookup(), Err(Status::Busy)), "cold projection");
                let mut permit = lane.acquire().await.map_err(|_| "fresh lane")?;
                assert!(
                    matches!(lookup(), Err(Status::Busy)),
                    "lane held by a writer"
                );

                let attempt = crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(admitted.continuity.next_command_id)?,
                );
                permit
                    .open_commit_window(attempt, |attempt| Box::new(attempt))
                    .park();
                drop(permit);
                assert!(matches!(lookup(), Err(Status::Busy)), "parked writer");
                let Err(unresolved) = lane.acquire().await else {
                    return Err("Forge lookup consumed the parked attempt".into());
                };
                let (_, parked) = unresolved.into_resolution();
                assert_eq!(parked.downcast_ref(), Some(&attempt));
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Forge lookup thread")??;
    Ok(())
}
