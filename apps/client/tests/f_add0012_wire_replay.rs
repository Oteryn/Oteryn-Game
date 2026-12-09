use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_protocol_oteryn::{
    self as wire, DomainSnapshot,
    item_view::{
        CharacterInventory, EquipmentSlot, EquippedItem, ItemEntry, ItemMoveDestination,
        ItemMoveIntent, STATE_DOMAIN_CHARACTER_INVENTORY, WorldTilePosition,
        decode_item_move_intent_with_equip_drop, encode_character_inventory_with_equip_drop,
    },
    world_map::{
        MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, STATE_DOMAIN_WORLD_MAP_VIEW,
        WorldMapViewDelta, WorldMapViewSnapshot, encode_world_map_delta, encode_world_map_snapshot,
    },
    world_spatial::{ActorPosition, StepDirection},
    world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot,
    },
};
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPABILITIES: &[u32] = &[4, 6, 12, 18];
const POSITION: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};
const MAP: MapViewHeader = MapViewHeader {
    content_generation: [0x11; 32],
    bundle_digest: [0x22; 32],
    reset_epoch: 1,
    origin: POSITION,
    first_visible_floor: 0,
};
const MOVED_REPLY: &[u8] = &[0x08, 0x01];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn admit_peer(peer: &mut DuplexStream, backpack: ItemEntry, sword: ItemEntry) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;

    let identity = id(4);
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: MAP.content_generation,
        actor_position: POSITION,
        own_identity: identity,
        entities: vec![WorldSpatialEntity {
            entity: EntityRef {
                identity,
                generation: 1,
            },
            kind: EntityKind::Player,
            position: POSITION,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
            motion: None,
            display_name: None,
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let inventory = encode_character_inventory_with_equip_drop(
        &CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![sword],
            equipment: vec![],
        },
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let map = encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: MAP,
        tiles: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let domains = [
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
        DomainSnapshot {
            domain_id: STATE_DOMAIN_CHARACTER_INVENTORY,
            revision: 1,
            snapshot_type: 1,
            payload: &inventory,
        },
        DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
            revision: 1,
            snapshot_type: 1,
            payload: &map,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn item_move_replies_clear_pending_and_converge_equipment_and_ground() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(10), replay()).await? })
        })?
        .join()
        .map_err(|_| "item move replay thread panicked")?
}

async fn replay() -> TestResult {
    let sword = ItemEntry {
        appearance_id: 0,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let backpack = ItemEntry {
        handle: 8.try_into()?,
        item_definition_ref: 2854.try_into()?,
        ..sword
    };
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (server, session) = tokio::join!(
        admit_peer(&mut peer, backpack, sword),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"item-move-replay",
                client_build_id: "item-move-replay",
                supported_capabilities: CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
        ),
    );
    server?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    while link.inventory_panel().rows() != [backpack, sword] {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }

    let hand = ItemMoveDestination::Equipment(EquipmentSlot::RightHand);
    let tile = TileCoord::new(POSITION.x, POSITION.y);
    let ground = ItemMoveDestination::Ground(WorldTilePosition {
        x: POSITION.x,
        y: POSITION.y,
        floor: POSITION.floor,
    });
    let mut sequence = 1;
    let mut equipped = false;
    for (ordinal, destination, expected_hand, expected_carried) in [
        (1, hand, Some(sword), vec![]),
        (2, ItemMoveDestination::MainBackpack, None, vec![sword]),
        (3, ground, None, vec![]),
    ] {
        assert!(link.item_drag_begin(DragItem {
            equipped,
            handle: sword.handle,
            count: 1
        }));
        link.item_drag_drop(Some(destination));
        assert!(link.item_movement().pending);

        let raw = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&raw)?.client_command(1)?;
        assert_eq!((command.command_id, command.command_type), (ordinal, 9));
        assert_eq!(
            decode_item_move_intent_with_equip_drop(command.payload, true)
                .map_err(|error| format!("{error:?}"))?,
            ItemMoveIntent {
                source: sword.handle,
                destination
            },
        );
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                ordinal,
                wire::CommandStatus::Accepted,
                MOVED_REPLY,
            )?,
        )
        .await?;

        let inventory = encode_character_inventory_with_equip_drop(
            &CharacterInventory {
                main_backpack: Some(backpack),
                entries: expected_carried.clone(),
                equipment: expected_hand
                    .into_iter()
                    .map(|item| EquippedItem {
                        slot: EquipmentSlot::RightHand,
                        item,
                    })
                    .collect(),
            },
            true,
        )
        .map_err(|error| format!("{error:?}"))?;
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                sequence,
                STATE_DOMAIN_CHARACTER_INVENTORY,
                ordinal,
                ordinal + 1,
                1,
                &inventory,
            )?,
        )
        .await?;

        let dropped = destination == ground;
        if dropped {
            let dropped_tile = MapTile {
                position: POSITION,
                items: vec![MapItem {
                    definition: MapDefinition::Item(sword.item_definition_ref),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::Handle(sword.handle),
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 0,
            };
            let map = encode_world_map_delta(
                &MAP,
                &WorldMapViewDelta {
                    header: MAP,
                    tiles: vec![dropped_tile],
                    cleared: vec![],
                },
            )
            .map_err(|error| format!("{error:?}"))?;
            sequence += 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, STATE_DOMAIN_WORLD_MAP_VIEW, 1, 2, 1, &map)?,
            )
            .await?;
        }

        equipped = expected_hand.is_some();
        loop {
            view.tick(&link).map_err(|error| format!("{error:?}"))?;
            let right_hand = link
                .equipment_slots()
                .into_iter()
                .find(|slot| slot.destination == hand && slot.available)
                .ok_or("available right hand")?;
            let expected_ground = dropped.then_some(DragItem {
                equipped: false,
                handle: sword.handle,
                count: 1,
            });
            if right_hand.item == expected_hand
                && link
                    .inventory_panel()
                    .rows()
                    .iter()
                    .copied()
                    .eq(std::iter::once(backpack).chain(expected_carried.iter().copied()))
                && view.item_drag_source(tile) == expected_ground
            {
                assert!(
                    !link.item_movement().pending,
                    "command {ordinal} still pending"
                );
                assert_eq!(link.item_movement().feedback, Some("Item moved"));
                break;
            }
            tokio::task::yield_now().await;
        }
    }
    task.abort();
    assert!(task.await.is_err_and(|error| error.is_cancelled()));
    Ok(())
}
