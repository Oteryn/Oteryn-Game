use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::item_rotate::{self as rotate, UseDisposition};
use oteryn_protocol_oteryn::world_map::{self as map, MapDefinition, MapItem, MapOrigin};
use oteryn_protocol_oteryn::world_object::UseTarget;
use oteryn_protocol_oteryn::world_spatial::{self as spatial, ActorPosition};
use oteryn_protocol_oteryn::world_spatial_entities as entities;
use oteryn_session::{Admission, Session, SessionEvent, read_frame, write_frame};
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[4, 6, 11, 12, 14, 15, 18, rotate::CAPABILITY_ITEM_ROTATE_V1];

#[test]
fn native_rotate_reply_and_duplicate_publish_one_sprite_update() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "Rotate replay thread panicked")?
}

fn uuid(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn replay() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(4096);
    let handle = NonZeroU64::new(7).ok_or("fixture handle")?;
    let header = map::MapViewHeader {
        content_generation: [0x11; 32],
        bundle_digest: [0x22; 32],
        reset_epoch: 0,
        origin: ActorPosition {
            x: 10,
            y: 20,
            floor: 7,
        },
        first_visible_floor: 7,
    };
    let before = MapItem {
        definition: MapDefinition::Item(NonZeroU32::new(42).ok_or("chair reference")?),
        count: 1,
        sub_type: 0,
        origin: MapOrigin::Handle(handle),
        appearance_id: 2358,
    };
    let after = MapItem {
        definition: MapDefinition::Item(NonZeroU32::new(43).ok_or("rotated chair reference")?),
        appearance_id: 2359,
        ..before
    };
    let tile = |item| map::MapTile {
        position: header.origin,
        items: vec![item],
        more: false,
        ground_speed: 0,
    };
    let snapshot = map::encode_world_map_snapshot(&map::WorldMapViewSnapshot {
        header,
        tiles: vec![tile(before)],
    })
    .map_err(|error| format!("map snapshot {error:?}"))?;
    let delta = map::encode_world_map_delta(
        &header,
        &map::WorldMapViewDelta {
            header,
            tiles: vec![tile(after)],
            cleared: vec![],
        },
    )
    .map_err(|error| format!("map delta {error:?}"))?;
    let target = UseTarget::Item(handle);
    let peer = tokio::spawn(async move {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&uuid(1))?,
                world_id: wire::WorldId::decode(&uuid(2))?,
                channel_id: wire::ChannelId::decode(&uuid(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        let player = entities::EntityRef {
            identity: uuid(4),
            generation: 1,
        };
        let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
            &entities::WorldSpatialEntitiesSnapshot {
                content_generation: header.content_generation,
                actor_position: header.origin,
                own_identity: player.identity,
                entities: vec![entities::WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: entities::EntityKind::Player,
                    entity: player,
                    position: header.origin,
                    detail: entities::EntityDetail::Actor {
                        direction: oteryn_session::StepDirection::South,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                }],
            },
        )
        .map_err(|error| format!("spatial entities {error:?}"))?;
        let inventory =
            wire::item_view::encode_character_inventory_with_equip_drop(&Default::default(), true)
                .map_err(|error| format!("inventory {error:?}"))?;
        let open = wire::item_view::encode_open_container(&Default::default())
            .map_err(|error| format!("open container {error:?}"))?;
        let views = wire::container_tree::encode_container_views(&Default::default())
            .map_err(|error| format!("container views {error:?}"))?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            40,
            &[
                wire::DomainSnapshot {
                    domain_id: spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    revision: 1,
                    snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    payload: &spatial,
                },
                wire::DomainSnapshot {
                    domain_id: wire::item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    revision: 1,
                    snapshot_type: wire::item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    payload: &inventory,
                },
                wire::DomainSnapshot {
                    domain_id: wire::item_view::STATE_DOMAIN_OPEN_CONTAINER,
                    revision: 1,
                    snapshot_type: wire::item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                    payload: &open,
                },
                wire::DomainSnapshot {
                    domain_id: wire::container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
                    revision: 1,
                    snapshot_type: wire::container_tree::SNAPSHOT_TYPE_CONTAINER_VIEWS_V1,
                    payload: &views,
                },
                wire::DomainSnapshot {
                    domain_id: map::STATE_DOMAIN_WORLD_MAP_VIEW,
                    revision: 1,
                    snapshot_type: map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                    payload: &snapshot,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }

        // Replay the original result and delta, then a delayed duplicate receipt
        // before the next command's own refusal. There is only one map update.
        let committed = &[0x08, 0x01];
        let refused = &[0x08, 0x04];
        for command_id in [7, 8] {
            let frame = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_id, command_id);
            assert_eq!(command.command_type, rotate::COMMAND_TYPE_ITEM_ROTATE);
            assert_eq!(rotate::decode(command.payload), Ok(UseTarget::Item(handle)));
            if command_id == 7 {
                write_frame(
                    &mut peer,
                    &wire::encode_command_result(
                        1,
                        41,
                        7,
                        wire::CommandStatus::Accepted,
                        committed,
                    )?,
                )
                .await?;
                write_frame(
                    &mut peer,
                    &wire::encode_state_delta(
                        1,
                        42,
                        map::STATE_DOMAIN_WORLD_MAP_VIEW,
                        1,
                        2,
                        map::DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                        &delta,
                    )?,
                )
                .await?;
            } else {
                write_frame(
                    &mut peer,
                    &wire::encode_command_result(
                        1,
                        43,
                        7,
                        wire::CommandStatus::DuplicateReplay,
                        committed,
                    )?,
                )
                .await?;
                write_frame(
                    &mut peer,
                    &wire::encode_command_result(1, 44, 8, wire::CommandStatus::Accepted, refused)?,
                )
                .await?;
            }
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(peer)
    });

    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            character_id: wire::CharacterId::decode(&uuid(4))?,
            schema_revision: 1,
            admission_material: b"fixture-grant",
            client_build_id: "i09-native-rotate",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    )
    .await?;
    assert_eq!(
        session.world_map_snapshot().ok_or("predecessor map")?.tiles,
        [tile(before)]
    );
    let request = rotate::encode(&target).map_err(|error| format!("Rotate request {error:?}"))?;
    let first = session
        .gated_command(
            rotate::CAPABILITY_ITEM_ROTATE_V1,
            rotate::COMMAND_TYPE_ITEM_ROTATE,
            &request,
        )
        .await?;
    assert_eq!(
        (first.command_id, first.server_sequence, first.status),
        (7, 41, wire::CommandStatus::Accepted)
    );
    assert_eq!(
        rotate::decode_use_result(&first.payload),
        Ok(UseDisposition::Committed)
    );
    assert_eq!(session.next_command_id(), 8);

    let events = session.wait_for_events(DEADLINE).await?;
    let [SessionEvent::WorldMap(update)] = events.as_slice() else {
        return Err(format!("expected exactly one map event, got {events:?}").into());
    };
    assert_eq!(
        (
            update.base_revision,
            update.new_revision,
            update.server_sequence
        ),
        (1, 2, 42)
    );
    assert_eq!(update.value.tiles, [tile(after)]);
    let second = session
        .gated_command(
            rotate::CAPABILITY_ITEM_ROTATE_V1,
            rotate::COMMAND_TYPE_ITEM_ROTATE,
            &request,
        )
        .await?;
    assert_eq!(
        (second.command_id, second.server_sequence, second.status),
        (8, 44, wire::CommandStatus::Accepted)
    );
    assert_eq!(
        rotate::decode_use_result(&second.payload),
        Ok(UseDisposition::StaleState)
    );
    let duplicates = session.take_duplicate_outcomes();
    let [duplicate] = duplicates.as_slice() else {
        return Err("expected the original command's duplicate receipt".into());
    };
    assert_eq!(
        (
            duplicate.command_id,
            duplicate.server_sequence,
            duplicate.status
        ),
        (7, 43, wire::CommandStatus::DuplicateReplay)
    );
    assert_eq!(duplicate.payload, first.payload);
    assert!(session.take_events().is_empty());
    assert_eq!(
        session
            .gated_snapshot(map::STATE_DOMAIN_WORLD_MAP_VIEW)
            .ok_or("map revision")?
            .revision,
        2
    );
    assert_eq!(
        session.world_map_snapshot().ok_or("rotated map")?.tiles,
        [tile(after)]
    );
    let _peer = peer.await??;
    Ok(())
}
