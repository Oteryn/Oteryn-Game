use super::*;
use crate::foundation::{ChannelId, GameSessionId, WorldId};
use crate::gameplay_transport::AdmissionRefusal;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAttempt, IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::item_view::{
    InventoryItems, ItemTargetObservation, ItemViewError, ItemViewSnapshotDomain, UseItemTarget,
    ViewItem,
};
use crate::gameplay_transport::world_map::{MapUpdate, MapViewError, SessionMapView};
use crate::gameplay_transport::world_spatial::{
    ActorPosition, ChannelEntities, ChannelEntity, VisibleKind, WorldSpatialObservation,
};
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1, EquipmentSlot,
    STATE_DOMAIN_OPEN_CONTAINER, decode_open_container,
};
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_refusal_detail,
};
use oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_map::{
    CAPABILITY_WORLD_MAP_VIEW_V1, MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader,
    SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1, STATE_DOMAIN_WORLD_MAP_VIEW, WorldMapViewSnapshot,
    encode_world_map_snapshot,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};
use std::cell::Cell;
use std::error::Error;
use std::num::{NonZeroU32, NonZeroU64};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    CubeReceiptUnavailable,
    CubeTimeout,
    TradeRead,
    MapToolProbe,
    CubeWriteUnknown,
    CorpseEventRead,
    SpatialCorpseEventRead,
    CorpseContentsUnavailable,
    CatalystSoulCoreReceiptUnavailable,
}

impl Failure {
    fn uses_corpse(self) -> bool {
        matches!(self, Self::CorpseEventRead | Self::CorpseContentsUnavailable | Self::SpatialCorpseEventRead)
    }

    fn corpse_key(self) -> ItemKey {
        if self == Self::SpatialCorpseEventRead { ItemKey::Entity(SPATIAL_CORPSE) } else { CORPSE }
    }
}

const CORPSE: ItemKey = ItemKey::Instance([4; 16]);
const SPATIAL_CORPSE: [u8; 16] = [8; 16];
const CORPSE_ENTRY: ItemKey = ItemKey::Instance([5; 16]);
const CATALYST: ItemKey = ItemKey::Instance([6; 16]);
const WEAPON: ItemKey = ItemKey::Instance([7; 16]);

struct Authority {
    failure: Failure,
    hits: Cell<u32>,
}

impl FreshAdmissionAuthority for Authority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: POSITION,
        })
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        if self.failure == Failure::CatalystSoulCoreReceiptUnavailable {
            let item = |key| ViewItem {
                    key,
                    item_definition_ref: NonZeroU32::MIN,
                    count: NonZeroU32::MIN,
                    appearance_id: 0,
                    sub_type: 0,
                };
            return Some(InventoryItems {
                entries: vec![item(CATALYST)],
                equipment: vec![(EquipmentSlot::RightHand, item(WEAPON))],
                ..InventoryItems::default()
            });
        }
        Some(InventoryItems::default())
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        let own = ChannelEntity {
            source_icons: Default::default(),
            motion: None,
            display_name: None,
            health_percent: 100,
            direction: oteryn_protocol_oteryn::world_spatial::StepDirection::South,
            kind: VisibleKind::Player,
            identity: actor.placement_identity(),
            generation: 1,
            position: POSITION,
            revision: 1,
        };
        let mut entities = vec![own];
        if self.failure == Failure::SpatialCorpseEventRead {
            entities.push(ChannelEntity {
                kind: VisibleKind::Corpse {
                    item_definition_ref: NonZeroU32::MIN,
                    native_appearance_id: None,
                },
                identity: SPATIAL_CORPSE,
                generation: 0,
                ..own
            });
        }
        Some(ChannelEntities {
            content_generation: [0x5c; 32],
            observer: own.identity,
            entities,
            lights: Default::default(),
            observed_at_ms: 0,
        })
    }

    async fn observe_world_map(
        &self,
        _: ExactActorRef,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        if view.revision() != 0 {
            return Some(Ok(None));
        }
        let tiles = if self.failure.uses_corpse() && self.failure != Failure::SpatialCorpseEventRead {
            let handle = items
                .map_view(&[CORPSE], |table| {
                    table.handle(&CORPSE).ok_or(ItemViewError::Encode)
                })
                .ok()?;
            vec![MapTile {
                position: POSITION,
                items: vec![MapItem {
                    definition: MapDefinition::Item(NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::Handle(handle),
                    appearance_id: 5964,
                }],
                more: false,
                ground_speed: 0,
            }]
        } else {
            Vec::new()
        };
        let payload = encode_world_map_snapshot(&WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [0x5c; 32],
                bundle_digest: [8; 32],
                reset_epoch: 0,
                origin: POSITION,
                first_visible_floor: POSITION.floor,
            },
            tiles,
        })
        .ok()?;
        *view = SessionMapView::starting_after(1);
        Some(Ok(Some(MapUpdate::Snapshot(ItemViewSnapshotDomain {
            domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
            revision: 1,
            snapshot_type: SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
            payload,
        }))))
    }

    async fn player_trade_item_available(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        _: Option<ItemKey>,
    ) -> Option<bool> {
        if self.failure == Failure::TradeRead && command.command_id == 1 {
            self.hits.set(self.hits.get() + 1);
            return None;
        }
        Some(true)
    }

    async fn use_drome_cube(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        _: UseIntent,
        _: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if self.failure == Failure::CubeTimeout && command.command_id == 1 {
            self.hits.set(self.hits.get() + 1);
            return std::future::pending().await;
        }
        if matches!(
            self.failure,
            Failure::CubeReceiptUnavailable | Failure::CubeWriteUnknown
        ) && command.command_id == 1
        {
            self.hits.set(self.hits.get() + 1);
            return Err(());
        }
        Ok(None)
    }

    async fn tame_mount(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        _: Option<ItemKey>,
        _: Option<ItemKey>,
        _: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        if self.failure == Failure::MapToolProbe && command.command_id == 1 {
            assert!(matches!(
                intent.use_with_map_item,
                Some(MapUseTarget::Object(_))
            ));
            self.hits.set(self.hits.get() + 1);
            return Err(());
        }
        Ok(None)
    }

    async fn use_event_item(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        _: UseIntent,
        source: Option<ItemKey>,
        _: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        if self.failure.uses_corpse() && command.command_id == 1 {
            assert_eq!(source, Some(self.failure.corpse_key()));
            self.hits.set(self.hits.get() + 1);
            return Err(());
        }
        Ok(None)
    }

    async fn use_soulpit_items(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if self.failure == Failure::CatalystSoulCoreReceiptUnavailable {
            assert_eq!((source, target), (Some(CATALYST), Some(WEAPON)));
            self.hits.set(self.hits.get() + 1);
            return Err(());
        }
        Ok(None)
    }

    async fn proficiency_catalyst_definition(&self, definition: NonZeroU32) -> bool {
        self.failure == Failure::CatalystSoulCoreReceiptUnavailable && definition == NonZeroU32::MIN
    }

    async fn use_proficiency_catalyst(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        source: ItemKey,
        target: ItemKey,
    ) -> Result<Option<UseOutcome>, ()> {
        assert_eq!((source, target), (CATALYST, WEAPON));
        Ok(Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        }))
    }

    async fn observe_item_target(
        &self,
        _: ExactActorRef,
        target: ItemKey,
    ) -> Option<ItemTargetObservation> {
        if !self.failure.uses_corpse() || target != self.failure.corpse_key() {
            return None;
        }
        Some(ItemTargetObservation {
            actor: POSITION,
            target: match self.failure {
                Failure::CorpseContentsUnavailable => UseItemTarget::Gone,
                _ => UseItemTarget::Corpse {
                    position: POSITION,
                    contents: vec![ViewItem {
                        key: CORPSE_ENTRY,
                        item_definition_ref: NonZeroU32::new(2).expect("loot definition"),
                        count: NonZeroU32::MIN,
                        appearance_id: 0,
                        sub_type: 0,
                    }],
                },
            },
        })
    }
}

const POSITION: ActorPosition = ActorPosition {
    x: 0,
    y: 0,
    floor: 7,
};

fn id(tag: u8) -> [u8; 16] {
    let mut id = [tag; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn run_wire_case(failure: Failure, target: Option<WorldObjectTarget>) -> Result<(), String> {
    let run = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(drive_use(failure, target))
                .map_err(|error| error.to_string())
        })
        .map_err(|error| error.to_string())?
        .join();
    match run {
        Ok(result) => result,
        Err(failure) => std::panic::resume_unwind(failure),
    }
}

async fn drive_use(
    failure: Failure,
    target: Option<WorldObjectTarget>,
) -> Result<(), Box<dyn Error>> {
    tokio::time::pause();
    let authority = Authority {
        failure,
        hits: Cell::new(0),
    };
    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let capabilities = [
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_ITEM_EQUIP_DROP_V1,
        CAPABILITY_ITEM_USE_V1,
        CAPABILITY_WORLD_INTERACTION_V1,
        CAPABILITY_WORLD_MAP_VIEW_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_REFUSAL_DETAIL_V1,
    ];
    let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &capabilities)
        .ok_or("capability selection")?;
    assert!(
        capabilities
            .iter()
            .all(|capability| selected.contains(*capability))
    );
    let admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&id(3))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence: None,
    };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: if failure == Failure::CatalystSoulCoreReceiptUnavailable {
            Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("weapon handle")?))
        } else {
            target.map(MapUseTarget::Object)
        },
        use_with_position: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    for command_id in [1, 2] {
        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: if command_id == 1 { &payload } else { &[] },
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
    }
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await;
    drop(server);
    let mut results = Vec::new();
    let mut open_container = None;
    while let Ok(len) = client.read_u32().await {
        let mut frame = vec![0; len as usize];
        client.read_exact(&mut frame).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            let (body, detail) =
                split_refusal_detail(reply.payload).map_err(|error| format!("{error:?}"))?;
            results.push((
                reply.command_id,
                reply.status,
                decode_use_result(body),
                detail,
            ));
        }
        if failure.uses_corpse() && envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                open_container = Some(
                    decode_open_container(delta.payload).map_err(|error| format!("{error:?}"))?,
                );
            }
        }
    }
    if failure == Failure::CatalystSoulCoreReceiptUnavailable {
        assert_eq!(results.len(), 2, "both commands must receive results");
        assert_eq!(results[0], (1, CommandStatus::Accepted, Ok(UseDisposition::Committed), None));
        assert_eq!(results[1].0, 2);
        assert_eq!(authority.hits.get(), 0, "catalyst USE must bypass the Soul Core receipt probe");
        return Ok(());
    }
    if failure.uses_corpse() {
        assert_eq!(results.len(), 2, "both commands must receive results");
        assert_eq!(authority.hits.get(), 0, "corpse USE must bypass the event receipt probe");
        assert_eq!(results[0].0, 1);
        assert_eq!(results[0].1, CommandStatus::Accepted);
        assert_eq!(results[1].0, 2);
        if failure != Failure::CorpseContentsUnavailable {
            assert_eq!(results[0].2, Ok(UseDisposition::Committed));
            let loot = open_container.ok_or("missing corpse contents")?;
            assert_eq!(loot.container_handle, Some(NonZeroU64::MIN));
            assert_eq!(loot.entries.len(), 1);
            assert_eq!(loot.entries[0].item_definition_ref.get(), 2);
        } else {
            assert_eq!(results[0].2, Ok(UseDisposition::StaleState));
            assert!(open_container.is_none());
        }
        return Ok(());
    }
    assert_eq!(authority.hits.get(), 1, "fault injection must be reached");
    if matches!(
        failure,
        Failure::CubeReceiptUnavailable | Failure::CubeTimeout | Failure::CubeWriteUnknown
    ) {
        assert!(results.is_empty(), "an unresolved USE must stay pending");
        let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(retained) =
            end
        else {
            return Err(format!("expected resumable disconnect, got {end:?}").into());
        };
        assert_eq!(retained.continuity.next_command_id, 1);
    } else {
        assert_eq!(
            results,
            [1, 2].map(|id| (
                id,
                CommandStatus::Rejected,
                Ok(UseDisposition::Rejected),
                Some(RefusalDetail::NotPossible),
            ))
        );
    }
    Ok(())
}

#[test]
fn cube_receipt_unavailable_keeps_use_pending() -> Result<(), String> {
    run_wire_case(Failure::CubeReceiptUnavailable, None)
}

#[test]
fn cube_probe_timeout_keeps_use_pending() -> Result<(), String> {
    run_wire_case(Failure::CubeTimeout, None)
}

#[test]
fn generic_use_authority_failure_keeps_connection_open() -> Result<(), String> {
    run_wire_case(Failure::TradeRead, None)
}

#[test]
fn dig_use_authority_failure_keeps_connection_open() -> Result<(), String> {
    run_wire_case(
        Failure::MapToolProbe,
        Some(WorldObjectTarget {
            placement: b"dig-target".to_vec(),
            expected_revision: 0,
        }),
    )
}

#[test]
fn fishing_use_authority_failure_keeps_connection_open() -> Result<(), String> {
    run_wire_case(
        Failure::MapToolProbe,
        Some(WorldObjectTarget {
            placement: b"fishing-target".to_vec(),
            expected_revision: 0,
        }),
    )
}

#[test]
fn use_rejection_frame_round_trips() -> Result<(), String> {
    run_wire_case(Failure::TradeRead, None)
}

#[test]
fn cube_unknown_write_closes_without_acknowledging_use() -> Result<(), String> {
    run_wire_case(Failure::CubeWriteUnknown, None)
}

#[test]
fn native_corpse_use_opens_loot_without_the_event_receipt_probe() -> Result<(), String> {
    run_wire_case(Failure::CorpseEventRead, None)
}

#[test]
fn native_corpse_use_reports_stale_when_contents_are_unavailable() -> Result<(), String> {
    run_wire_case(Failure::CorpseContentsUnavailable, None)
}

#[test]
fn spatial_corpse_use_bypasses_the_unavailable_event_receipt() -> Result<(), String> {
    run_wire_case(Failure::SpatialCorpseEventRead, None)
}

#[test]
fn catalyst_use_bypasses_the_unavailable_soul_core_receipt() -> Result<(), String> {
    run_wire_case(Failure::CatalystSoulCoreReceiptUnavailable, None)
}
