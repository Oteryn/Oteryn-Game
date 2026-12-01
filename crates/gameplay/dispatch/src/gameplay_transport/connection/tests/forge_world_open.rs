use super::*;
use crate::durability::DurabilityError;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementPositionSnapshot, NodeId};
use crate::gameplay_transport::bundle_map_position;
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::forge_world_open::{inspect_tile, reachable_tile};
use crate::gameplay_transport::item_view::ViewItem;
use crate::gameplay_transport::session_ingress::SessionCommands;
use crate::gameplay_transport::{AutoWalkRoute, AutoWalkTarget};
use crate::map::{
    boot::{BootPins, boot},
    facts::ItemDefinition,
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
#[allow(
    dead_code,
    reason = "shared PostgreSQL fixture also exercises item transfer"
)]
#[path = "../../../../../../../apps/game-server/tests/support/item_transfer_postgres_harness.rs"]
mod fixture;

use fixture::{Harness, TestResult, debug, id};

const FORGE: u16 = 37122;
const CHEST: u16 = 2472;
const FORGE_POS: TilePos = TilePos {
    x: 3,
    y: 0,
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

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            actor_position: ActorPosition {
                floor: -self.at.floor,
                ..self.at
            },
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

fn bundle_actor_position(admitted: &mut AdmittedSession) -> Result<ActorPosition, Box<dyn Error>> {
    // The boot fixture has walkable ground at x=2, adjacent to the Forge test tile.
    let start = TilePos { x: 2, ..FORGE_POS };
    let (bytes, pins) = crate::map::boot::tests::bundle();
    let map_revision = format!(
        "sha256:{}",
        pins.digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let map = boot(
        &bytes,
        &BootPins {
            bundle: pins,
            map_revision,
            start,
        },
        admitted.world_id,
        admitted.channel_id,
        |key| {
            let reference = NonZeroU32::new(match key {
                "item:box" => 1,
                "item:coin" => 2,
                _ => return None,
            })?;
            Some(ItemDefinition {
                reference,
                solid: Some(key == "item:box"),
                pickupable: key == "item:coin",
                blocks_projectile: false,
                door: false,
            })
        },
    )?;
    let room = crate::content::qualify_native_entry_room(admitted.world_id)
        .map_err(|error| format!("{error:?}"))?;
    let cells = map
        .movement_cells(room.movement_cells())
        .map_err(|error| format!("{error:?}"))?;
    let pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        map.frame_binding_digest(admitted.world_id),
        map.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        NodeId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1])?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(|error| format!("{error:?}"))?;
    let slot = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(|error| format!("{error:?}"))?;
    let actor = runtime
        .commit_fresh_session(slot)
        .map_err(|error| format!("{error:?}"))?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(|error| format!("{error:?}"))?;
    admitted.runtime_actor = Some(actor);
    Ok(bundle_map_position(&mut runtime, &cells, actor)
        .ok_or("bundle actor position")?
        .at)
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
                let mut session = positioned()?;
                let at = bundle_actor_position(&mut session)?;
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
                        at,
                        tiles: [tile(FORGE_POS)?, tile(other_floor)?, tile(farther)?],
                        holder_busy: busy,
                        commands: SessionCommands::default(),
                        input_calls: Cell::new(0),
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
                        walk: None,
                    };
                    let mut admitted = session;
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
                            (CommandStatus::Accepted, &[status][..]),
                            "Forge command 6391 with payload {payload:?}"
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
    resumed_malformed_forge(FULL, CommandStatus::Rejected, &[])
}

#[test]
fn forge_world_open_resume_replies_unavailable_with_either_capability_missing()
-> Result<(), Box<dyn Error + Send + Sync>> {
    for supported in [&FULL[..5], &[4, 6, 12, 14, CAPABILITY_FORGE_WORLD_OPEN_V1]] {
        resumed_malformed_forge(
            supported,
            CommandStatus::Accepted,
            &Status::Unavailable.encode(),
        )?;
    }
    Ok(())
}

fn resumed_malformed_forge(
    supported: &'static [u32],
    status: CommandStatus,
    expected_payload: &[u8],
) -> Result<(), Box<dyn Error + Send + Sync>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(scope, || {
                run(async {
                    let mut admitted = resumed_positioned()?;
                    let at = bundle_actor_position(&mut admitted)?;
                    let authority = ForgeAuthority {
                        at,
                        tiles: [tile(FORGE_POS)?, tile(FORGE_POS)?, tile(FORGE_POS)?],
                        holder_busy: false,
                        commands: SessionCommands::default(),
                        input_calls: Cell::new(0),
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
                        walk: None,
                    };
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
                    // Both retries must replay the refusal regardless of the replacement bytes.
                    let (end, frames) = drive_session(
                        &authority,
                        admitted,
                        &[command(&valid[..7])?, command(&[])?, command(&valid)?],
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
                    assert_eq!(authority.input_calls.get(), 0, "entered gameplay input");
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
                        x: i32::from(FORGE_POS.x) - 1,
                        y: i32::from(FORGE_POS.y),
                        floor: i16::from(FORGE_POS.floor),
                    };
                    let authority = ForgeAuthority {
                        at,
                        tiles: [tile(FORGE_POS)?, tile(FORGE_POS)?, tile(FORGE_POS)?],
                        holder_busy: false,
                        commands: SessionCommands::default(),
                        input_calls: Cell::new(0),
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
                        walk: Some(WalkProbe {
                            position,
                            steps: Cell::new(0),
                        }),
                    };
                    let walk = encode_target_move_intent(TargetMoveIntent::Walk(ActorPosition {
                        x: at.x + 5,
                        y: at.y,
                        floor: -at.floor,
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
    let source = include_str!("../../forge_world_open.rs");
    assert!(!source.contains("spell_lane_permit("));
    assert!(!source.contains("loop_ground("));
    // The held and parked states are rejected by both checks. The second check
    // also closes the race where the writer intervenes after the first check.
    assert!(source.contains("lane.try_observe_read_fence().ok_or(Status::Busy)?"));
    assert!(source.contains("lane.try_observe_unchanged(&fence).ok_or(Status::Busy)?"));

    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async {
                let harness = Harness::create(admin, "forge_world_open").await?;
                let result = check_forge_projection(&harness).await;
                let cleanup = harness.cleanup().await;
                result.and(cleanup)
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Forge lookup thread")??;
    Ok(())
}

async fn check_forge_projection(harness: &Harness) -> TestResult {
    use crate::content::channel_content_pin::ChannelContentPin;
    use crate::foundation::{
        CharacterId, CharacterLease, CommandId, CommandRef, MovementLocalPosition,
    };
    use crate::gameplay_transport::{
        composed_test_owner::{ComposedTestOwner, empty_capabilities},
        world_map::SessionMapView,
    };
    use crate::map::{boot::BootPins, facts::ItemDefinition};
    use tokio::sync::Mutex;

    let seal = harness.recovery.seal_current().map_err(debug)?;
    let character = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let fence = fixture::fence()?;
    let world_id = fence.runtime_scope.world_id();
    let channel_id = fence.runtime_scope.channel_id().ok_or("Channel scope")?;
    let session = fence.game_session_id;
    let lease = CharacterLease::new(
        CharacterId::decode(fence.character_id.as_bytes())?,
        fence.character_lease_generation,
    )
    .map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world_id, None);
    let generation = controller.active().ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let room = pin.qualified_room();

    let forge = "oteryn:item.tibia.i37122";
    let box_key = "oteryn:item.tibia.i2854";
    let reference = |key: &str| index.definition_ref("Item", key, index.revision(key)?);
    // The existing row fixture places its second Item above the ground at x = 7.
    let (bytes, bundle) = crate::map::boot::tests::bundle_with_item_ids(
        (
            box_key,
            reference(box_key).ok_or("backpack definition")?.get() - 1,
        ),
        (forge, reference(forge).ok_or("Forge definition")?.get() - 1),
    );
    let pos = TilePos {
        x: 7,
        y: 0,
        floor: -7,
    };
    let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
    let world = crate::map::boot::boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle,
            start: pos,
        },
        world_id,
        channel_id,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(key == box_key),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let content_pin = ChannelContentPin::from_activation(
        world_id,
        pin.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        world.map_revision_digest(),
        (i32::from(pos.x), i32::from(pos.y), -i16::from(pos.floor)),
    );

    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel_id,
        NodeId::decode(&id(1))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        content_pin,
    )
    .map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, lease)
        .map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            actor,
            MovementLocalPosition {
                x: i32::from(pos.x),
                y: i32::from(pos.y),
                floor: -i16::from(pos.floor),
            },
        )
        .map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        fence.runtime_scope,
        fence.scope_ownership_generation,
        door_content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .map_err(debug)?,
    );
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(
        crate::native_admission_source::descriptor::ProducerDescriptor::new(
            "platform-test".into(), ("127.0.0.1".into(), 1), "source.test".into(),
            "source.test".into(), vec![CertificateDer::from(
                include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec(),
            )],
            vec![CertificateDer::from(
                include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec(),
            )],
            PrivateKeyDer::try_from(
                include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec(),
            )?,
        ).map_err(debug)?,
    );
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let mut owner = ComposedTestOwner {
        root: &harness.root,
        character: &character,
        holder: &harness.node,
        evidence: &evidence,
        world_id,
        channel_id,
        required_capabilities: empty_capabilities(world_id, channel_id)?,
        runtime: &runtime,
        room,
        door: &door,
        spells: &spells,
        achievements: &achievements,
        imported_charms: &charms,
    }
    .build();
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let mut admitted = AdmittedSession {
        world_id,
        channel_id,
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(fence),
        ..positioned()?
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, FULL)
            .ok_or("Forge capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(COMMAND_TYPE_FORGE_WORLD_OPEN)
    );
    let payload = payload(pos, 1, FORGE)?;
    let lookup = async |expected: Status, case| {
        let routing::Dispatch::Reply(status, bytes) =
            routing::forge_world_open::route(&owner, admitted, &payload).await
        else {
            return Err(format!("{case}: missing Forge reply"));
        };
        assert_eq!(
            (status, bytes.as_slice()),
            (CommandStatus::Accepted, expected.encode().as_slice()),
            "{case}"
        );
        Ok(())
    };
    lookup(Status::Busy, "cold projection").await?;

    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice()).bind(native.source_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    let mut view = SessionMapView::default();
    let mut items =
        crate::gameplay_transport::item_view::SessionItemView::resume(Default::default())
            .with_map_view();
    assert!(
        owner
            .observe_world_map(actor, &mut view, &mut items)
            .await
            .ok_or("world map producer unavailable")?
            .map_err(debug)?
            .is_some()
    );
    eprintln!("Forge world map producer published the Ground projection");
    lookup(Status::Opened, "free writer lane").await?;

    let mut permit = owner.spell_lane.acquire().await.map_err(|_| "fresh lane")?;
    lookup(Status::Busy, "lane held by a writer").await?;
    let attempt = CommandRef::new(
        session,
        CommandId::new(admitted.continuity.next_command_id)?,
    );
    permit
        .open_commit_window(attempt, |attempt| Box::new(attempt))
        .park();
    drop(permit);
    lookup(Status::Busy, "parked writer").await?;
    let Err(unresolved) = owner.spell_lane.acquire().await else {
        return Err("Forge lookup consumed the parked attempt".into());
    };
    let (_, parked) = unresolved.into_resolution();
    assert_eq!(parked.downcast_ref(), Some(&attempt));
    Ok(())
}
