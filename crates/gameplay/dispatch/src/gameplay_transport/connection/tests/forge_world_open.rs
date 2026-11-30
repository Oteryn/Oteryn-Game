use super::*;
use crate::durability::{DurabilityError, spell_owner_commit::SpellLane};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::forge_world_open::{
    inspect_tile, projected_ground_permit, reachable_tile,
};
use crate::gameplay_transport::item_view::ViewItem;
use crate::gameplay_transport::session_ingress::SessionCommands;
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
    world_map::MapDefinition,
    world_spatial::ActorPosition,
};
use std::num::NonZeroU32;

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
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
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
                        calls: Cell::new(0),
                        training_calls: Cell::new(0),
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

/// Pause the Ground cache miss at the holder boundary and use the production
/// read/lane ordering through command 6391.
#[test]
fn forge_world_open_does_not_exclude_item_moves_during_ground_read()
-> Result<(), Box<dyn Error + Send + Sync>> {
    struct PausedGroundRead {
        lane: SpellLane,
        reading: tokio::sync::Notify,
        resume: tokio::sync::Notify,
    }

    impl FreshAdmissionAuthority for PausedGroundRead {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Unavailable)
        }

        async fn forge_world_open(&self, _: AdmittedSession, _: Request) -> Option<Status> {
            let read = async {
                self.reading.notify_one();
                self.resume.notified().await;
                Some(())
            };
            let acquire = async { self.lane.acquire().await.ok() };
            let _permit = projected_ground_permit(read, acquire).await?;
            Some(Status::NotAForge)
        }
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let admitted = positioned()?;
                let holder = PausedGroundRead {
                    lane: SpellLane::new(admitted.world_id, admitted.channel_id),
                    reading: Default::default(),
                    resume: Default::default(),
                };
                let request = payload(FORGE_POS, 1, FORGE)?;
                let route = super::super::routing::forge_world_open::route(&holder, admitted, &request);
                tokio::pin!(route);
                tokio::select! {
                    () = holder.reading.notified() => {}
                    _ = &mut route => return Err("Forge finished before the Ground read".into()),
                }
                assert!(
                    holder.lane.try_acquire_unparked().is_some(),
                    "a Ground projection must leave the Channel spell lane available for an item move",
                );
                holder.resume.notify_one();
                let Dispatch::Reply(status, reply) = route.await else {
                    return Err("Forge did not reply after the Ground read".into());
                };
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(reply, Status::NotAForge.encode());
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "forge Ground read thread")??;
    Ok(())
}
