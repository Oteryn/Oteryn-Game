use super::*;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::{ChannelId, GameSessionId, WorldId};
use crate::gameplay_transport::AdmissionRefusal;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAttempt, IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::item_view::{
    InventoryItems, ItemTargetObservation, ItemViewSnapshotDomain, UseItemTarget, ViewItem,
};
use crate::gameplay_transport::world_map::{MapUpdate, MapViewError, SessionMapView};
use crate::gameplay_transport::world_spatial::{ActorPosition, WorldSpatialObservation};
use crate::map::boot::BundleWorld;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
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
use std::num::{NonZeroU32, NonZeroU64};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    CubeReceiptUnavailable,
    CubeTimeout,
    TradeRead,
    MapToolProbe,
    CubeWriteUnknown,
    WorldMachine,
    FluidFallback,
    EventObjectTimeout,
}

struct Authority {
    failure: Failure,
    hits: Cell<u32>,
    machine: Option<Machine>,
    imbuement_checked: Cell<bool>,
    key_checked: Cell<bool>,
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
        Some(if self.failure == Failure::FluidFallback {
            fluid_inventory()
        } else {
            InventoryItems::default()
        })
    }

    async fn observe_item_target(
        &self,
        _: ExactActorRef,
        target: ItemKey,
    ) -> Option<ItemTargetObservation> {
        (target == ItemKey::Entity(id(4))).then_some(ItemTargetObservation {
            actor: POSITION,
            target: UseItemTarget::Corpse {
                position: POSITION,
                contents: Vec::new(),
            },
        })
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

    async fn use_event_world_object(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        if self.failure == Failure::EventObjectTimeout {
            self.hits.set(self.hits.get() + 1);
            return std::future::pending().await;
        }
        Ok(None)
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

    async fn use_imbuement_item(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: UseIntent,
        source: Option<ItemKey>,
        _: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        if self.failure == Failure::FluidFallback {
            assert_eq!(source, Some(fluid_source()));
            self.imbuement_checked.set(true);
        }
        None
    }

    async fn use_key_on_door(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        source: ItemKey,
        _: WorldObjectTarget,
    ) -> Option<UseOutcome> {
        if self.failure == Failure::FluidFallback {
            assert_eq!(source, fluid_source());
            self.key_checked.set(true);
        }
        None
    }

    async fn use_fluid_on_map(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        source: ItemKey,
        _: WorldObjectTarget,
    ) -> Option<UseOutcome> {
        if self.failure != Failure::FluidFallback {
            return None;
        }
        assert_eq!(source, fluid_source());
        assert!(self.imbuement_checked.get(), "imbuement handler before fluid");
        assert!(self.key_checked.get(), "key handler before fluid");
        self.hits.set(self.hits.get() + 1);
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
    }

    fn is_mount_taming_machine(&self, _: &UseIntent) -> bool {
        self.machine.is_some()
    }

    async fn use_soul_war_source_items(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: UseIntent,
        _: Option<ItemKey>,
        _: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        assert!(
            self.machine.is_none(),
            "machine USE must reach its receipt before Soul War"
        );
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
        if let Some(machine) = &self.machine {
            self.hits.set(self.hits.get() + 1);
            return Ok(Some(UseOutcome {
                disposition: machine.disposition(intent),
                ..UseOutcome::rejected()
            }));
        }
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

fn fluid_source() -> ItemKey {
    ItemKey::Instance(id(6))
}

fn fluid_inventory() -> InventoryItems {
    let item = |key| ViewItem {
        appearance_id: 0,
        key,
        item_definition_ref: NonZeroU32::MIN,
        count: NonZeroU32::MIN,
        sub_type: 0,
    };
    InventoryItems {
        main_backpack: Some(item(ItemKey::Instance(id(5)))),
        entries: vec![item(fluid_source())],
        equipment: Vec::new(),
    }
}

pub(super) fn run_fluid_fallback_case() -> Result<(), String> {
    run_wire_case(
        Failure::FluidFallback,
        Some(WorldObjectTarget {
            placement: b"fluid-target".to_vec(),
            expected_revision: 0,
        }),
    )
}

/// An owner that waited until its time ended and had no pass issued nothing. The route still
/// reports an unknown write, and the proof of the attempt lets the serve loop repeat it.
#[tokio::test(start_paused = true)]
async fn an_owner_that_only_waited_until_its_deadline_is_proven_unissued()
-> Result<(), Box<dyn Error>> {
    let authority = Authority {
        failure: Failure::EventObjectTimeout,
        hits: Cell::new(0),
        machine: None,
        imbuement_checked: Cell::default(),
        key_checked: Cell::default(),
    };
    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    let selected = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_WORLD_INTERACTION_V1],
    )
    .ok_or("capability selection")?;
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
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::WorldObject(WorldObjectTarget {
            placement: b"harvest-target".to_vec(),
            expected_revision: 0,
        }),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let (dispatch, proof) = crate::durability::track_holder_use(async {
        let dispatch = Box::pin(route(
            &authority,
            actor,
            &mut admitted,
            ClientCommandView {
                command_id: 1,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
            &mut None,
            &mut None,
            &None,
        ))
        .await;
        (
            dispatch,
            crate::durability::checkout_refusal_ended_attempt(false),
        )
    })
    .await;
    assert_eq!(authority.hits.get(), 1);
    assert!(matches!(dispatch, Err(WriteState::IssuedUnknown(_))));
    assert!(proof.is_some(), "an attempt without a pass issued nothing");
    Ok(())
}

#[test]
fn fresh_corpse_use_does_not_enter_carried_receipt_probe() -> Result<(), Box<dyn Error>> {
    let authority = Authority {
        failure: Failure::CubeReceiptUnavailable,
        hits: Cell::new(0),
        machine: None,
        imbuement_checked: Cell::default(),
        key_checked: Cell::default(),
    };
    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    let capabilities = [
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_USE_V1,
        CAPABILITY_RUNE_USE_V1,
    ];
    let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &capabilities)
        .ok_or("capability selection")?;
    assert!(selected.contains(CAPABILITY_RUNE_USE_V1));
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
    let handle = NonZeroU64::MIN;
    assert_eq!(view.resolve(handle), Some(ItemKey::Entity(id(4))));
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

    assert_eq!(authority.hits.get(), 0, "corpse USE probed a carried receipt");
    assert!(matches!(
        dispatch,
        Ok(Dispatch::UseItem(OpenDecision::Open, Some(_)))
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
        machine: None,
        imbuement_checked: Cell::default(),
        key_checked: Cell::default(),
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
    let handle = if failure == Failure::FluidFallback {
        let mut view = SessionItemView::resume(Default::default());
        view.snapshot(fluid_inventory(), None)
            .map_err(|error| format!("{error:?}"))?;
        view.table().handle(&fluid_source()).ok_or("fluid source handle")?
    } else {
        NonZeroU64::MIN
    };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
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
        let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(retained) =
            end
        else {
            return Err(format!("expected resumable disconnect, got {end:?}").into());
        };
        assert_eq!(retained.continuity.next_command_id, 1);
    } else {
        let rejected = |id| (
            id,
            CommandStatus::Rejected,
            Ok(UseDisposition::Rejected),
            Some(RefusalDetail::NotPossible),
        );
        let first = if failure == Failure::FluidFallback {
            (1, CommandStatus::Accepted, Ok(UseDisposition::Committed), None)
        } else {
            rejected(1)
        };
        assert_eq!(results, [first, rejected(2)]);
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
fn world_machine_taming_dispatch() -> Result<(), String> {
    let run = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(drive_world_machine_taming())
                .map_err(|error| error.to_string())
        })
        .map_err(|error| error.to_string())?;
    run.join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

struct Machine {
    map: BundleWorld,
    index: ItemDefinitionIndex,
    actor_tile: Cell<TilePos>,
}

impl Machine {
    fn disposition(&self, intent: UseIntent) -> UseDisposition {
        use transport::world_map::MapViewSource;
        let facts = self.map.facts().pinned();
        let map = MapViewSource {
            overlay: self.map.overlay(),
            facts: &facts,
            content_generation: [0x5c; 32],
            reset_epoch: 0,
        };
        if let (UseTarget::ItemByDefinition(reference), Some(MapUseTarget::Object(target))) =
            (intent.target, intent.use_with_map_item)
            && let Some((source, _)) = self.index.definition_at(reference)
        {
            match transport::mount_taming::world_item_rule(
                source,
                &self.index,
                &map,
                self.actor_tile.get(),
                &target,
            ) {
                Ok(Some(target)) => {
                    assert_ne!(
                        target.receipt_identity(id(6)),
                        target.receipt_identity(id(7))
                    );
                    assert_eq!(target.rule.chance, 61);
                    assert_eq!(target.rule.decide(0), 0);
                    assert!(
                        target
                            .rule
                            .effects(target.rule.decide(u64::MAX))
                            .is_some_and(|(consume, remove, _)| consume && !remove)
                    );
                    if source == "oteryn:item.tibia.i12801" {
                        let draw = 3_u64 << 62;
                        assert!(
                            target
                                .rule
                                .effects(target.rule.decide(draw))
                                .is_some_and(|(consume, remove, _)| !consume && !remove)
                        );
                    }
                    UseDisposition::Committed
                }
                Ok(None) => UseDisposition::NothingToUse,
                Err(disposition) => disposition,
            }
        } else {
            UseDisposition::NothingToUse
        }
    }
}

async fn drive_world_machine_taming() -> Result<(), Box<dyn Error>> {
    use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
    use crate::map::facts::ItemDefinition;
    use crate::map::overlay::map_revision;
    use crate::map::view::placement_key;

    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let tin_lizzard = "oteryn:item.tibia.i12319";
    let uniwheel = "oteryn:item.tibia.i12800";
    let keys = br#"{
        "schema":"OTERYN_NATIVE_ITEM_KEYS/v1",
        "records":[
            ["oteryn:item.tibia.i12305","definition-r1"],
            ["oteryn:item.tibia.i12319","definition-r1"],
            ["oteryn:item.tibia.i12800","definition-r1"],
            ["oteryn:item.tibia.i12801","definition-r1"]
        ]
    }"#;
    let index = ItemDefinitionIndex::decode(keys).map_err(|err| format!("{err:?}"))?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, pins) = bundle_with_item_ids(
        (
            tin_lizzard,
            reference(tin_lizzard)
                .ok_or("tin lizzard definition")?
                .get()
                - 1,
        ),
        (
            uniwheel,
            reference(uniwheel).ok_or("uniwheel definition")?.get() - 1,
        ),
    );
    let base = crate::map::load(&bytes, &pins).map_err(|err| format!("{err:?}"))?;
    let start = TilePos {
        x: 6,
        y: 0,
        floor: -7,
    };
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle: pins,
            start,
        },
        world_id,
        channel_id,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(|err| format!("{err:?}"))?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    let capabilities = [
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_ITEM_USE_V1,
        CAPABILITY_WORLD_INTERACTION_V1,
        CAPABILITY_WORLD_MAP_VIEW_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ];
    let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &capabilities)
        .ok_or("capability selection")?;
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
    let authority = Authority {
        failure: Failure::WorldMachine,
        hits: Cell::new(0),
        imbuement_checked: Cell::default(),
        key_checked: Cell::default(),
        machine: Some(Machine {
            map,
            index,
            actor_tile: Cell::new(start),
        }),
    };
    let machine = authority.machine.as_ref().ok_or("machine fixture")?;
    let tin_key = "oteryn:item.tibia.i12305";
    let oil = "oteryn:item.tibia.i12801";
    for (source, x, actor_x, revision, expected) in [
        (tin_key, 6, 6, 0, UseDisposition::Committed),
        (oil, 7, 6, 0, UseDisposition::Committed),
        (tin_key, 7, 6, 0, UseDisposition::NothingToUse),
        (oil, 7, 6, 1, UseDisposition::StaleState),
        (oil, 7, 5, 0, UseDisposition::TooFar),
    ] {
        let pos = TilePos { x, ..start };
        let mut placement = machine.map.overlay().base().digest().to_vec();
        placement.extend_from_slice(
            &placement_key(pos, 1)
                .ok_or("machine placement")?
                .to_be_bytes(),
        );
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(
                machine
                    .index
                    .definition_ref("Item", source, "definition-r1")
                    .ok_or("tool definition")?,
            ),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: revision,
            })),
            use_with_position: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        machine.actor_tile.set(TilePos {
            x: actor_x,
            ..start
        });
        authority.hits.set(0);
        let dispatch = route(
            &authority,
            actor,
            &mut admitted,
            ClientCommandView {
                command_id: 1,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
            &mut None,
            &mut None,
            &None,
        )
        .await;
        assert_eq!(authority.hits.get(), 1, "dispatch must reach taming");
        let Ok(Dispatch::Use(use_outcome)) = dispatch else {
            return Err("missing USE outcome".into());
        };
        assert_eq!(use_outcome.disposition, expected, "{source} at {pos:?}");
    }
    Ok(())
}

struct CarriedUseRoutes {
    used: Cell<[Option<ItemKey>; 2]>,
    container_busy: Cell<bool>,
    fallback_reads: Cell<u32>,
}

impl FreshAdmissionAuthority for CarriedUseRoutes {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn drome_use_candidate(&self, _: NonZeroU32) -> bool {
        false
    }

    async fn use_drome_cube(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: UseIntent,
        _: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        // An unavailable Drome holder would interrupt these ordinary uses.
        Err(())
    }

    async fn observe_item_target(
        &self,
        _: ExactActorRef,
        _: ItemKey,
    ) -> Option<ItemTargetObservation> {
        self.fallback_reads.set(self.fallback_reads.get() + 1);
        None
    }

    async fn observe_container(
        &self,
        _: ExactActorRef,
        _: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        target: ItemKey,
    ) -> Option<ContainerObservation> {
        if self.container_busy.get() {
            transport::park_command(transport::HolderBusy::deadline());
            return None;
        }
        Some(if target == ItemKey::Instance(id(60)) {
            ContainerObservation::Container {
                carried: true,
                parent: None,
                capacity: 20,
                entries: vec![carried_route_item(61)],
            }
        } else if target == ItemKey::Instance(id(61)) {
            ContainerObservation::Container {
                carried: true,
                parent: Some(ItemKey::Instance(id(60))),
                capacity: 20,
                entries: vec![carried_route_item(62), carried_route_item(63)],
            }
        } else {
            ContainerObservation::NotAContainer
        })
    }

    async fn use_item_completion(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        let mut used = self.used.get();
        let index = usize::try_from(command.command_id.checked_sub(3)?).ok()?;
        *used.get_mut(index)? = Some(item);
        self.used.set(used);
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
    }
}

fn carried_route_item(tag: u8) -> ViewItem {
    ViewItem {
        key: ItemKey::Instance(id(tag)),
        item_definition_ref: NonZeroU32::new(u32::from(tag)).unwrap_or(NonZeroU32::MIN),
        appearance_id: 0,
        count: NonZeroU32::MIN,
        sub_type: 0,
    }
}

#[test]
fn rune_capability_preserves_backpack_bag_food_and_timed_use_routes() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(carried_use_routes())
                .map_err(|error| error.to_string())
        })
        .map_err(|error| error.to_string())?
        .join()
        .unwrap_or_else(|error| std::panic::resume_unwind(error))
}

async fn carried_use_routes() -> Result<(), Box<dyn Error>> {
    let world_id = WorldId::decode(&id(1))?;
    let channel_id = ChannelId::decode(&id(2))?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    // Capability 4 requires 6 and 14 also requires 12. Without them the production
    // selector drops the dependants.
    for supported in [&[4, 6, 12, 14, 15][..], &[4, 6, 12, 14, 15, 22][..]] {
        let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
            .ok_or("capability selection")?;
        assert_eq!(selected.as_slice(), supported);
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
        view.snapshot(
            InventoryItems {
                main_backpack: Some(carried_route_item(60)),
                ..InventoryItems::default()
            },
            None,
        )
        .map_err(|error| format!("{error:?}"))?;
        let mut item_view = Some(view);
        let mut containers = Some(ContainerViewState::default());
        let authority = CarriedUseRoutes {
            used: Cell::new([None, None]),
            container_busy: Cell::new(false),
            fallback_reads: Cell::new(0),
        };
        for (command_id, tag) in [(1, 60), (2, 61), (3, 62), (4, 63)] {
            let key = ItemKey::Instance(id(tag));
            let handle = (1..=4)
                .filter_map(NonZeroU64::new)
                .find(|handle| item_view.as_ref().and_then(|view| view.resolve(*handle)) == Some(key))
                .ok_or("visible carried handle")?;
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(handle),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            let command = ClientCommandView {
                command_id,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            };
            if command_id == 1 {
                authority.container_busy.set(true);
                let parked = transport::detect_parked_command(route(
                    &authority, actor, &mut admitted, command, &mut item_view, &mut containers, &None,
                ))
                .await;
                assert!(parked.is_err());
                assert_eq!(authority.fallback_reads.get(), 0);
                authority.container_busy.set(false);
            }
            let dispatch = route(
                &authority, actor, &mut admitted, command, &mut item_view, &mut containers, &None,
            ).await;
            if command_id <= 2 {
                assert!(matches!(
                    dispatch,
                    Ok(Dispatch::UseItem(OpenDecision::Open, Some(_)))
                ), "container {tag} must open with {supported:?}");
            } else {
                assert!(matches!(
                    dispatch,
                    Ok(Dispatch::Use(UseOutcome { disposition: UseDisposition::Committed, .. }))
                ), "nested item {tag} must reach carried USE with {supported:?}");
            }
        }
        assert_eq!(authority.used.get(), [Some(ItemKey::Instance(id(62))), Some(ItemKey::Instance(id(63)))]);
    }
    Ok(())
}
