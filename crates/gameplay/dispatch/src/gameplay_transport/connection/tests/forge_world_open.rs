use super::*;
use crate::durability::DurabilityError;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::bundle_map_position;
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::forge_world_open::{inspect_tile, reachable_tile};
use crate::gameplay_transport::item_view::ViewItem;
use crate::gameplay_transport::session_ingress::SessionCommands;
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
    world_map::MapDefinition,
    world_spatial::ActorPosition,
};
use std::num::NonZeroU32;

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
