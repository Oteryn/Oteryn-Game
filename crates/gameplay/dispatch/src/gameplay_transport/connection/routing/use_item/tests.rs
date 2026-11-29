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
    InventoryItems, ItemTargetObservation, ItemViewSnapshotDomain, UseItemTarget,
};
use crate::gameplay_transport::world_map::{MapUpdate, MapViewError, SessionMapView};
use crate::gameplay_transport::world_spatial::{ActorPosition, WorldSpatialObservation};
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_VIEW_MOVE_V1, STATE_DOMAIN_OPEN_CONTAINER,
};
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_refusal_detail,
};
use oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_map::{
    CAPABILITY_WORLD_MAP_VIEW_V1, MapViewHeader, SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
    STATE_DOMAIN_WORLD_MAP_VIEW, WorldMapViewSnapshot, encode_world_map_snapshot,
};
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_RUNE_USE_V1, COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition,
    WorldObjectTarget, decode_use_result, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command,
};
use std::cell::Cell;
use std::error::Error;
use std::num::NonZeroU64;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    CubeReceiptUnavailable,
    CubeTimeout,
    TradeRead,
    MapToolProbe,
    CubeWriteUnknown,
}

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
        Some(InventoryItems::default())
    }

    async fn observe_item_target(
        &self,
        _: ExactActorRef,
        target: ItemKey,
    ) -> Option<ItemTargetObservation> {
        (target == ItemKey::Entity(id(4)) || target == ItemKey::Instance(id(4))).then_some(
            ItemTargetObservation {
                actor: POSITION,
                target: UseItemTarget::Corpse {
                    position: POSITION,
                    contents: Vec::new(),
                },
            },
        )
    }

    async fn observe_world_map(
        &self,
        _: ExactActorRef,
        view: &mut SessionMapView,
        _: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        if view.revision() != 0 {
            return Some(Ok(None));
        }
        let payload = encode_world_map_snapshot(&WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [0x5c; 32],
                bundle_digest: [8; 32],
                reset_epoch: 0,
                origin: POSITION,
                first_visible_floor: POSITION.floor,
            },
            tiles: Vec::new(),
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

#[test]
fn fresh_corpse_use_does_not_enter_carried_receipt_probe() -> Result<(), Box<dyn Error>> {
    probe_corpse_use(false)
}

#[test]
fn fresh_native_corpse_use_does_not_enter_carried_receipt_probe() -> Result<(), Box<dyn Error>> {
    probe_corpse_use(true)
}

fn probe_corpse_use(native: bool) -> Result<(), Box<dyn Error>> {
    let authority = Authority {
        failure: Failure::CubeReceiptUnavailable,
        hits: Cell::new(0),
    };
    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    let mut capabilities = vec![
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_USE_V1,
        CAPABILITY_RUNE_USE_V1,
    ];
    if native {
        capabilities.extend([
            CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
        ]);
    }
    let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &capabilities)
        .ok_or("capability selection")?;
    assert!(selected.contains(CAPABILITY_RUNE_USE_V1));
    assert_eq!(selected.contains(CAPABILITY_WORLD_MAP_VIEW_V1), native);
    let mut admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&id(3))?,
        world_id,
        channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence: None,
    };
    let mut view = SessionItemView::resume(Default::default());
    let (handle, key) = if native {
        let key = ItemKey::Instance(id(4));
        let handle = view
            .map_view(&[key], |table| Ok(table.handle(&key)))
            .map_err(|error| format!("{error:?}"))?
            .ok_or("native corpse handle")?;
        (handle, key)
    } else {
        view.attach_spatial_handles(&mut [WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Corpse,
            entity: EntityRef {
                identity: id(4),
                generation: 0,
            },
            position: POSITION,
            detail: EntityDetail::Object {
                item_definition_ref: 4240,
                quantity: 1,
                item_handle: None,
            },
        }])
        .map_err(|error| format!("{error:?}"))?;
        (NonZeroU64::MIN, ItemKey::Entity(id(4)))
    };
    assert_eq!(view.resolve(handle), Some(key));
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let dispatch = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(route(
            &authority,
            actor,
            &mut admitted,
            ClientCommandView {
                command_id: 1,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
            &mut Some(view),
            &mut None,
            &None,
        ));

    assert_eq!(
        authority.hits.get(),
        0,
        "corpse USE probed a carried receipt"
    );
    assert!(matches!(
        dispatch,
        Some(Dispatch::UseItem(OpenDecision::Open, Some(delta))) if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER
    ));
    Ok(())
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
        use_with_map_item: target.map(MapUseTarget::Object),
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
    assert_eq!(authority.hits.get(), 1, "fault injection must be reached");

    let mut results = Vec::new();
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
    }
    if matches!(
        failure,
        Failure::CubeReceiptUnavailable | Failure::CubeTimeout | Failure::CubeWriteUnknown
    ) {
        assert!(results.is_empty(), "an unresolved USE must stay pending");
        let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(
            retained,
        ) = end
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
